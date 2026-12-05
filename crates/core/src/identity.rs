//! The long-term identity of this device: one Ed25519 key pair.
//!
//! The public key is the user's address. There is no account, phone number or
//! e-mail behind it.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use iroh::{EndpointId, SecretKey};
use zeroize::Zeroizing;

use crate::sealed;

/// The secret key of this device.
///
/// The key file is sealed with the device key when the platform provides
/// one (Android Keystore, see [`sealed`]); otherwise it is a plain file
/// readable only by the owner.
pub struct Identity {
    secret: SecretKey,
}

impl Identity {
    /// Generates a new identity and writes it to `path`.
    ///
    /// Refuses to overwrite an existing file, because that would destroy the
    /// previous identity for good.
    pub fn create(path: &Path) -> Result<Self> {
        let secret = SecretKey::generate();
        let bytes = Zeroizing::new(secret.to_bytes());
        sealed::write_secret(path, sealed::IDENTITY, bytes.as_slice(), true)
            .with_context(|| format!("cannot create identity file {}", path.display()))?;
        Ok(Self { secret })
    }

    /// Loads the identity stored at `path`.
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = sealed::read_secret(path, sealed::IDENTITY)
            .with_context(|| format!("cannot read identity file {}", path.display()))?
            .ok_or_else(|| anyhow!("cannot read identity file {}: not found", path.display()))?;
        let Ok(bytes) = <[u8; 32]>::try_from(bytes.as_slice()) else {
            bail!("identity file {} is damaged", path.display());
        };
        let bytes = Zeroizing::new(bytes);
        Ok(Self {
            secret: SecretKey::from_bytes(&bytes),
        })
    }

    /// Returns `true` if an identity file exists at `path`.
    pub fn exists(path: &Path) -> bool {
        path.is_file()
    }

    /// The public identifier other people use to add this device as a contact.
    pub fn id(&self) -> EndpointId {
        self.secret.public()
    }

    /// A throwaway identity that lives only in memory, for tests.
    #[cfg(test)]
    pub(crate) fn in_memory() -> Self {
        Self {
            secret: SecretKey::generate(),
        }
    }

    pub(crate) fn secret_key(&self) -> SecretKey {
        self.secret.clone()
    }

    /// The raw secret key, for an encrypted archive. Never store it in clear.
    pub fn secret_bytes(&self) -> [u8; 32] {
        self.secret.to_bytes()
    }

    /// Replaces the identity at `path` with the secret key from an archive.
    /// The identity that was there is gone for good.
    pub fn restore(path: &Path, secret: [u8; 32]) -> Result<Self> {
        let secret = Zeroizing::new(secret);
        sealed::write_secret(path, sealed::IDENTITY, secret.as_slice(), false)
            .with_context(|| format!("cannot write identity file {}", path.display()))?;
        Ok(Self {
            secret: SecretKey::from_bytes(&secret),
        })
    }
}

/// The conventional location of the identity file inside a data directory.
pub fn default_path(data_dir: &Path) -> PathBuf {
    data_dir.join("identity.key")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_then_load_gives_the_same_id() {
        let dir = std::env::temp_dir().join(format!("komunikator-id-{}", rand::random::<u64>()));
        let path = default_path(&dir);
        let created = Identity::create(&path).unwrap();
        let loaded = Identity::load(&path).unwrap();
        assert_eq!(created.id(), loaded.id());
        assert!(Identity::create(&path).is_err(), "must not overwrite");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn restore_replaces_the_identity() {
        let dir = std::env::temp_dir().join(format!("komunikator-id-{}", rand::random::<u64>()));
        let path = default_path(&dir);
        let first = Identity::create(&path).unwrap();
        let other = SecretKey::generate();
        let restored = Identity::restore(&path, other.to_bytes()).unwrap();
        assert_ne!(first.id(), restored.id());
        assert_eq!(Identity::load(&path).unwrap().id(), other.public());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
