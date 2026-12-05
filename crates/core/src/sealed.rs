//! Secrets at rest: the identity key and the Nano wallet seed.
//!
//! A platform with a hardware keystore hands the core a 32-byte device key
//! before anything is opened (Android: a key wrapped by Android Keystore,
//! see `DeviceKey.kt`). Secret files are then sealed with ChaCha20-Poly1305
//! under that key, so a copy of the app's files is useless without the
//! phone that made it.
//!
//! Layout of a sealed file: the 12 magic bytes ending in the format version,
//! a random 12-byte nonce, then the ciphertext and its 16-byte tag. The
//! additional data is the magic bytes and what the file holds ("purpose"),
//! so an identity key cannot be passed off as a wallet seed or the reverse.
//!
//! Without a device key (the desktop app and the terminal client, for now)
//! files are written as before, readable only by the owner. A plain file read
//! while a device key is set is sealed in place: older installations move
//! over on their first start, and the plain copy is overwritten with zeros
//! first (flash storage may still keep old blocks: full-disk encryption is
//! what covers those).

use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

use anyhow::{Context, Result, anyhow, ensure};
use aws_lc_rs::{
    aead::{self, Aad, LessSafeKey, Nonce, UnboundKey},
    rand::fill,
};
use zeroize::Zeroizing;

/// Length of the device key.
pub const KEY_LEN: usize = 32;

/// Length of the ChaCha20-Poly1305 tag.
const TAG_LEN: usize = 16;

/// "SZEPT-SEJF", a zero byte and the format version.
const MAGIC: &[u8; 12] = b"SZEPT-SEJF\x00\x01";

/// What the identity key file holds.
pub const IDENTITY: &str = "szept/identity";

/// What the Nano wallet seed file holds.
pub const NANO_SEED: &str = "szept/nano-seed";

static DEVICE_KEY: Mutex<Option<Zeroizing<[u8; KEY_LEN]>>> = Mutex::new(None);

/// Sets the device key, or forgets it with `None`. Call it before the first
/// secret is read: the identity and the wallet seed are sealed with it.
pub fn set_device_key(key: Option<&[u8]>) -> Result<()> {
    let key = match key {
        None => None,
        Some(bytes) => {
            let array: [u8; KEY_LEN] = bytes
                .try_into()
                .map_err(|_| anyhow!("the device key must be {KEY_LEN} bytes"))?;
            Some(Zeroizing::new(array))
        }
    };
    *DEVICE_KEY
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = key;
    Ok(())
}

/// Whether secrets are sealed with a device key on this device.
pub fn has_device_key() -> bool {
    DEVICE_KEY
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .is_some()
}

fn device_key() -> Option<Zeroizing<[u8; KEY_LEN]>> {
    DEVICE_KEY
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Whether `stored` is a sealed file rather than a plain secret.
pub fn is_sealed(stored: &[u8]) -> bool {
    stored.starts_with(MAGIC)
}

fn aead_key(key: &[u8; KEY_LEN]) -> Result<LessSafeKey> {
    let unbound = UnboundKey::new(&aead::CHACHA20_POLY1305, key)
        .map_err(|_| anyhow!("the device key is not usable"))?;
    Ok(LessSafeKey::new(unbound))
}

fn additional_data(purpose: &str) -> Vec<u8> {
    [MAGIC.as_slice(), purpose.as_bytes()].concat()
}

/// Seals `plain` under `key`. Every call draws a fresh random nonce.
pub fn seal_with(key: &[u8; KEY_LEN], purpose: &str, plain: &[u8]) -> Result<Vec<u8>> {
    let mut nonce = [0u8; aead::NONCE_LEN];
    fill(&mut nonce).map_err(|_| anyhow!("no randomness available"))?;
    let mut buffer = Zeroizing::new(plain.to_vec());
    aead_key(key)?
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(additional_data(purpose)),
            &mut *buffer,
        )
        .map_err(|_| anyhow!("cannot encrypt"))?;
    let mut out = Vec::with_capacity(MAGIC.len() + nonce.len() + buffer.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&buffer);
    Ok(out)
}

/// Opens a file sealed by [`seal_with`] for the same `purpose`.
pub fn open_with(key: &[u8; KEY_LEN], purpose: &str, stored: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let header = MAGIC.len() + aead::NONCE_LEN;
    ensure!(
        is_sealed(stored) && stored.len() >= header + TAG_LEN,
        "not a sealed Szept file"
    );
    let mut nonce = [0u8; aead::NONCE_LEN];
    nonce.copy_from_slice(&stored[MAGIC.len()..header]);
    let mut buffer = Zeroizing::new(stored[header..].to_vec());
    let len = aead_key(key)?
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(additional_data(purpose)),
            &mut buffer,
        )
        .map_err(|_| anyhow!("the file was altered, or sealed with another device's key"))?
        .len();
    buffer.truncate(len);
    Ok(buffer)
}

/// Reads the secret file at `path` with the device key, if one is set.
/// `Ok(None)` means there is no such file.
pub fn read_secret(path: &Path, purpose: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
    read_secret_with(path, purpose, device_key().as_deref())
}

/// Writes the secret file at `path`, sealed when a device key is set.
/// With `create_new` an existing file is never replaced.
pub fn write_secret(path: &Path, purpose: &str, plain: &[u8], create_new: bool) -> Result<()> {
    write_secret_with(path, purpose, plain, create_new, device_key().as_deref())
}

/// [`read_secret`] with an explicit key, for tests and tools.
pub fn read_secret_with(
    path: &Path,
    purpose: &str,
    key: Option<&[u8; KEY_LEN]>,
) -> Result<Option<Zeroizing<Vec<u8>>>> {
    let stored = match fs::read(path) {
        Ok(bytes) => Zeroizing::new(bytes),
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("cannot read {}", path.display())),
    };
    if is_sealed(&stored) {
        let key = key.ok_or_else(|| {
            anyhow!(
                "{} is sealed with this device's key, which is not available",
                path.display()
            )
        })?;
        return open_with(key, purpose, &stored)
            .map(Some)
            .with_context(|| format!("cannot open {}", path.display()));
    }
    if let Some(key) = key {
        // An older installation: seal the plain file now.
        let sealed = seal_with(key, purpose, &stored)?;
        wipe(path);
        replace(path, &sealed)?;
    }
    Ok(Some(stored))
}

/// [`write_secret`] with an explicit key, for tests and tools.
pub fn write_secret_with(
    path: &Path,
    purpose: &str,
    plain: &[u8],
    create_new: bool,
    key: Option<&[u8; KEY_LEN]>,
) -> Result<()> {
    let data = match key {
        Some(key) => Zeroizing::new(seal_with(key, purpose, plain)?),
        None => Zeroizing::new(plain.to_vec()),
    };
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .with_context(|| format!("cannot create directory {}", dir.display()))?;
    }
    if create_new {
        let mut file = options()
            .create_new(true)
            .open(path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        file.write_all(&data)?;
        file.sync_all()?;
        Ok(())
    } else {
        replace(path, &data)
    }
}

fn options() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

fn temporary(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

/// Writes `data` next to `path`, then renames it over `path`.
fn replace(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = temporary(path);
    let mut file = options()
        .create(true)
        .truncate(true)
        .open(&tmp)
        .with_context(|| format!("cannot write {}", tmp.display()))?;
    file.write_all(data)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

/// Overwrites a plain secret file with zeros before it is replaced.
/// Best effort: a failure here must not stop the migration.
fn wipe(path: &Path) {
    let Ok(len) = fs::metadata(path).map(|meta| meta.len()) else {
        return;
    };
    let Ok(len) = usize::try_from(len) else {
        return;
    };
    if let Ok(mut file) = fs::OpenOptions::new().write(true).open(path) {
        let _ = file.write_all(&vec![0u8; len]);
        let _ = file.sync_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; KEY_LEN] = [7; KEY_LEN];
    const OTHER: [u8; KEY_LEN] = [9; KEY_LEN];

    fn dir() -> PathBuf {
        std::env::temp_dir().join(format!("szept-sealed-{}", rand::random::<u64>()))
    }

    #[test]
    fn seal_then_open() {
        let sealed = seal_with(&KEY, IDENTITY, b"secret").unwrap();
        assert!(is_sealed(&sealed));
        assert_eq!(
            open_with(&KEY, IDENTITY, &sealed).unwrap().as_slice(),
            b"secret"
        );
    }

    #[test]
    fn every_seal_differs() {
        let a = seal_with(&KEY, IDENTITY, b"secret").unwrap();
        let b = seal_with(&KEY, IDENTITY, b"secret").unwrap();
        assert_ne!(a, b, "the nonce must be fresh");
    }

    #[test]
    fn wrong_key_purpose_or_byte_is_refused() {
        let sealed = seal_with(&KEY, IDENTITY, b"secret").unwrap();
        assert!(open_with(&OTHER, IDENTITY, &sealed).is_err());
        assert!(open_with(&KEY, NANO_SEED, &sealed).is_err());
        for i in 0..sealed.len() {
            let mut bad = sealed.clone();
            bad[i] ^= 1;
            assert!(open_with(&KEY, IDENTITY, &bad).is_err(), "byte {i}");
        }
        assert!(open_with(&KEY, IDENTITY, &sealed[..sealed.len() - 1]).is_err());
        assert!(open_with(&KEY, IDENTITY, b"").is_err());
    }

    #[test]
    fn plain_file_is_sealed_on_first_read_with_a_key() {
        let dir = dir();
        let path = dir.join("identity.key");
        write_secret_with(&path, IDENTITY, &[5; 32], true, None).unwrap();
        assert_eq!(fs::read(&path).unwrap(), vec![5; 32]);

        let read = read_secret_with(&path, IDENTITY, Some(&KEY))
            .unwrap()
            .unwrap();
        assert_eq!(read.as_slice(), &[5; 32]);
        let stored = fs::read(&path).unwrap();
        assert!(is_sealed(&stored), "migrated to a sealed file");
        assert!(!temporary(&path).exists());

        // Sealed now: readable with the key, refused without it.
        let again = read_secret_with(&path, IDENTITY, Some(&KEY))
            .unwrap()
            .unwrap();
        assert_eq!(again.as_slice(), &[5; 32]);
        assert!(read_secret_with(&path, IDENTITY, None).is_err());
        assert!(read_secret_with(&path, IDENTITY, Some(&OTHER)).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn create_new_never_replaces() {
        let dir = dir();
        let path = dir.join("wallet.seed");
        write_secret_with(&path, NANO_SEED, &[1; 32], true, Some(&KEY)).unwrap();
        assert!(write_secret_with(&path, NANO_SEED, &[2; 32], true, Some(&KEY)).is_err());
        write_secret_with(&path, NANO_SEED, &[3; 32], false, Some(&KEY)).unwrap();
        let read = read_secret_with(&path, NANO_SEED, Some(&KEY))
            .unwrap()
            .unwrap();
        assert_eq!(read.as_slice(), &[3; 32]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_file_is_none() {
        let path = dir().join("nothing");
        assert!(
            read_secret_with(&path, IDENTITY, Some(&KEY))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn device_key_must_be_32_bytes() {
        assert!(set_device_key(Some(&[0; 31])).is_err());
        assert!(!has_device_key());
    }
}
