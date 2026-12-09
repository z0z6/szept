//! Post-quantum authentication of contacts: ML-DSA-65 (FIPS 204) next to
//! Ed25519.
//!
//! The TLS handshake already encrypts every connection with a hybrid
//! post-quantum key exchange, so a recording made today stays secret. Who is
//! on the other end, though, is proven only by an Ed25519 key, which a future
//! quantum computer could forge. This module adds a second proof that it
//! cannot forge:
//!
//! 1. Both sides negotiate the protocol [`crate::protocol::ALPN_PQ`].
//! 2. Each side signs, with its ML-DSA-65 key, a value exported from this
//!    very TLS session (RFC 8446, section 7.5), its role and both
//!    identifiers. The signature cannot be replayed on another connection.
//! 3. The other side checks the signature and the key's fingerprint against
//!    the one remembered for that contact ([`Pins`]). The first key seen is
//!    remembered (trust on first use); comparing the safety number in person
//!    marks it verified. A different key later, or a contact that suddenly
//!    falls back to the old protocol, closes the connection.
//!
//! The ML-DSA key is derived from the Ed25519 secret seed, so it needs no
//! file and no change to archives. A quantum computer recovers the Ed25519
//! *scalar* from a public key, never the seed it was hashed from, so it learns
//! nothing about the ML-DSA key.

use std::{
    collections::BTreeMap,
    fmt, fs,
    path::{Path, PathBuf},
    str::FromStr,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use aws_lc_rs::signature::{
    KeyPair, ML_DSA_65, ML_DSA_65_SIGNING, PqdsaKeyPair, UnparsedPublicKey,
};
use iroh::{EndpointId, endpoint::Connection};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use tokio::time::timeout;
use zeroize::Zeroizing;

use crate::identity::Identity;

/// Derivation context of the ML-DSA seed from the Ed25519 seed.
const SEED_CONTEXT: &str = "szept 2026-12 ml-dsa-65 identity seed v1";

/// Derivation context of a public key's fingerprint.
const FINGERPRINT_CONTEXT: &str = "szept 2026-12 ml-dsa-65 public key fingerprint v1";

/// Derivation context of the safety number.
const SAFETY_CONTEXT: &str = "szept 2026-12 safety number v1";

/// Label of the TLS exporter that binds a signature to one connection.
const EXPORTER_LABEL: &[u8] = b"EXPORTER-szept-pq-auth-v1";

/// Domain separation of the signed transcript.
const DOMAIN: &[u8] = b"szept/pq-auth/v1\0";

/// Upper bound for one hello: an ML-DSA-65 key (1952 bytes) and signature
/// (3309 bytes) with room to spare.
pub(crate) const MAX_HELLO_LEN: usize = 8 * 1024;

/// How long the other side may take to answer with its hello.
const HELLO_TIMEOUT: Duration = Duration::from_secs(15);

/// This device's ML-DSA-65 key.
pub struct PqIdentity {
    key: PqdsaKeyPair,
    public: Vec<u8>,
}

impl PqIdentity {
    /// Derives the ML-DSA-65 key from the identity's secret seed.
    pub fn from_identity(identity: &Identity) -> Result<Self> {
        let secret = Zeroizing::new(identity.secret_bytes());
        let seed = Zeroizing::new(blake3::derive_key(SEED_CONTEXT, secret.as_slice()));
        let key = PqdsaKeyPair::from_seed(&ML_DSA_65_SIGNING, seed.as_slice())
            .map_err(|_| anyhow!("cannot derive the ML-DSA key"))?;
        let public = key.public_key().as_ref().to_vec();
        Ok(Self { key, public })
    }

    /// The raw ML-DSA-65 public key.
    pub fn public(&self) -> &[u8] {
        &self.public
    }

    /// The fingerprint of the public key.
    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(&self.public)
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>> {
        let mut signature = vec![0u8; ML_DSA_65_SIGNING.signature_len()];
        let len = self
            .key
            .sign(message, &mut signature)
            .map_err(|_| anyhow!("cannot sign with ML-DSA"))?;
        signature.truncate(len);
        Ok(signature)
    }
}

impl fmt::Debug for PqIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PqIdentity({})", self.fingerprint())
    }
}

/// A short, fixed-size digest of an ML-DSA public key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    pub fn of(public_key: &[u8]) -> Self {
        Self(blake3::derive_key(FINGERPRINT_CONTEXT, public_key))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({self})")
    }
}

impl FromStr for Fingerprint {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        ensure!(
            text.len() == 64 && text.is_ascii(),
            "a fingerprint has 64 hex digits"
        );
        let mut bytes = [0u8; 32];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)?;
        }
        Ok(Self(bytes))
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Fingerprint {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// What this device remembers about a contact's ML-DSA key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub fingerprint: Fingerprint,
    /// The person compared the safety number with the contact.
    pub verified: bool,
}

/// The outcome of checking a contact's key against what is remembered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    /// The key is the one remembered.
    Known,
    /// The contact had no key yet; this one is now remembered.
    Learned,
    /// The contact proves a different key than the one remembered.
    Mismatch,
}

/// The ML-DSA keys of contacts, stored as a JSON file next to the address
/// book. Keyed by the contact's identifier.
#[derive(Debug)]
pub struct Pins {
    path: PathBuf,
    by_peer: BTreeMap<String, Pin>,
}

impl Pins {
    /// Loads the pins from `path`. A missing file means none.
    pub fn load(path: &Path) -> Result<Self> {
        let by_peer = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("key file {} is damaged", path.display()))?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(err) => {
                return Err(err).with_context(|| format!("cannot read {}", path.display()));
            }
        };
        Ok(Self {
            path: path.to_owned(),
            by_peer,
        })
    }

    pub fn get(&self, peer: &EndpointId) -> Option<Pin> {
        self.by_peer.get(&peer.to_string()).copied()
    }

    pub fn is_pinned(&self, peer: &EndpointId) -> bool {
        self.by_peer.contains_key(&peer.to_string())
    }

    /// Checks `fingerprint` against the one remembered for `peer`, and
    /// remembers it if there was none. A mismatch never replaces the key.
    pub fn check(&mut self, peer: &EndpointId, fingerprint: &Fingerprint) -> Result<Check> {
        match self.get(peer) {
            Some(pin) if pin.fingerprint == *fingerprint => Ok(Check::Known),
            Some(_) => Ok(Check::Mismatch),
            None => {
                self.by_peer.insert(
                    peer.to_string(),
                    Pin {
                        fingerprint: *fingerprint,
                        verified: false,
                    },
                );
                self.save()?;
                Ok(Check::Learned)
            }
        }
    }

    /// Marks the key of `peer` as checked in person, or takes that back.
    pub fn set_verified(&mut self, peer: &EndpointId, verified: bool) -> Result<()> {
        let Some(pin) = self.by_peer.get_mut(&peer.to_string()) else {
            bail!("this contact has not proven a post-quantum key yet");
        };
        pin.verified = verified;
        self.save()
    }

    /// Forgets the key of `peer`, after the contact was removed or got a new
    /// identifier. Returns `false` if there was none.
    pub fn remove(&mut self, peer: &EndpointId) -> Result<bool> {
        let removed = self.by_peer.remove(&peer.to_string()).is_some();
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    fn save(&self) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(&self.by_peer)?)?;
        fs::rename(&tmp, &self.path)
            .with_context(|| format!("cannot write {}", self.path.display()))
    }
}

/// The conventional location of the pins inside a data directory.
pub fn default_path(data_dir: &Path) -> PathBuf {
    data_dir.join("pq_keys.json")
}

/// Post-quantum authentication for a [`crate::Node`].
#[derive(Clone)]
pub struct PqConfig {
    pub identity: Arc<PqIdentity>,
    pub pins: Arc<Mutex<Pins>>,
}

impl fmt::Debug for PqConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PqConfig")
            .field("identity", &self.identity)
            .finish_non_exhaustive()
    }
}

/// The safety number of two devices: 60 digits in 12 groups of 5, the same
/// on both phones. It covers both Ed25519 identifiers and, when known, both
/// ML-DSA keys. Equal numbers, compared in person or on a call, mean nobody
/// sits in between.
pub fn safety_number(
    me: &EndpointId,
    my_key: &Fingerprint,
    peer: &EndpointId,
    peer_key: Option<&Fingerprint>,
) -> String {
    fn part(id: &EndpointId, key: Option<&Fingerprint>) -> Vec<u8> {
        let mut out = id.as_bytes().to_vec();
        match key {
            Some(key) => {
                out.push(1);
                out.extend_from_slice(key.as_bytes());
            }
            None => out.push(0),
        }
        out
    }
    let mut parts = [part(me, Some(my_key)), part(peer, peer_key)];
    parts.sort();
    let mut hasher = blake3::Hasher::new_derive_key(SAFETY_CONTEXT);
    for part in &parts {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    let mut digest = [0u8; 60];
    hasher.finalize_xof().fill(&mut digest);
    digest
        .chunks(5)
        .map(|chunk| {
            let value = chunk
                .iter()
                .fold(0u64, |acc, byte| (acc << 8) | u64::from(*byte));
            format!("{:05}", value % 100_000)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// One side's proof: its ML-DSA public key and its signature over the
/// transcript of this connection.
#[derive(Serialize, Deserialize)]
struct Hello {
    public_key: Vec<u8>,
    signature: Vec<u8>,
}

/// Which side of the connection signs.
#[derive(Clone, Copy)]
enum Role {
    Dialer = 0,
    Acceptor = 1,
}

/// A value both sides derive from this TLS session and nobody else can.
fn binding(conn: &Connection) -> Result<[u8; 32]> {
    let mut out = [0u8; 32];
    conn.export_keying_material(&mut out, EXPORTER_LABEL, b"")
        .map_err(|_| anyhow!("cannot bind to the TLS session"))?;
    Ok(out)
}

fn transcript(
    binding: &[u8; 32],
    role: Role,
    signer: &EndpointId,
    verifier: &EndpointId,
) -> Vec<u8> {
    [
        DOMAIN,
        binding.as_slice(),
        &[role as u8],
        signer.as_bytes().as_slice(),
        verifier.as_bytes().as_slice(),
    ]
    .concat()
}

/// Checks a hello against `transcript` and returns the key's fingerprint.
fn verify(bytes: &[u8], transcript: &[u8]) -> Result<Fingerprint> {
    let hello: Hello = postcard::from_bytes(bytes).context("malformed post-quantum hello")?;
    ensure!(
        hello.public_key.len() == ML_DSA_65_SIGNING.public_key_len(),
        "unexpected ML-DSA key length"
    );
    UnparsedPublicKey::new(&ML_DSA_65, &hello.public_key)
        .verify(transcript, &hello.signature)
        .map_err(|_| anyhow!("the contact's ML-DSA signature is invalid"))?;
    Ok(Fingerprint::of(&hello.public_key))
}

/// Runs the post-quantum handshake on a fresh connection negotiated with
/// [`crate::protocol::ALPN_PQ`], before any other stream. The dialer opens
/// the first bidirectional stream and speaks first. Returns the fingerprint
/// of the key the other side proved.
pub(crate) async fn handshake(
    conn: &Connection,
    me: &PqIdentity,
    my_id: EndpointId,
    dialer: bool,
) -> Result<Fingerprint> {
    let peer = conn.remote_id();
    let binding = binding(conn)?;
    let (mine, theirs) = if dialer {
        (Role::Dialer, Role::Acceptor)
    } else {
        (Role::Acceptor, Role::Dialer)
    };
    let hello = Hello {
        public_key: me.public().to_vec(),
        signature: me.sign(&transcript(&binding, mine, &my_id, &peer))?,
    };
    let ours = postcard::to_stdvec(&hello)?;
    let expected = transcript(&binding, theirs, &peer, &my_id);
    if dialer {
        let (mut send, mut recv) = conn.open_bi().await.context("connection lost")?;
        send.write_all(&ours).await.context("connection lost")?;
        send.finish().context("connection lost")?;
        let bytes = timeout(HELLO_TIMEOUT, recv.read_to_end(MAX_HELLO_LEN))
            .await
            .map_err(|_| anyhow!("the contact did not prove its post-quantum key in time"))??;
        verify(&bytes, &expected)
    } else {
        let (mut send, mut recv) = timeout(HELLO_TIMEOUT, conn.accept_bi())
            .await
            .map_err(|_| anyhow!("the contact did not prove its post-quantum key in time"))?
            .context("connection lost")?;
        let bytes = timeout(HELLO_TIMEOUT, recv.read_to_end(MAX_HELLO_LEN))
            .await
            .map_err(|_| anyhow!("the contact did not prove its post-quantum key in time"))??;
        // Answer only someone who proved their key.
        let fingerprint = verify(&bytes, &expected)?;
        send.write_all(&ours).await.context("connection lost")?;
        send.finish().context("connection lost")?;
        Ok(fingerprint)
    }
}

#[cfg(test)]
mod tests {
    use iroh::SecretKey;

    use super::*;

    fn identity() -> Identity {
        let dir = std::env::temp_dir().join(format!("szept-pq-{}", rand::random::<u64>()));
        Identity::create(&crate::identity::default_path(&dir)).unwrap()
    }

    #[test]
    fn key_follows_the_identity() {
        let ala = identity();
        let a = PqIdentity::from_identity(&ala).unwrap();
        let b = PqIdentity::from_identity(&ala).unwrap();
        assert_eq!(a.public(), b.public(), "derived, not random");
        assert_eq!(a.public().len(), ML_DSA_65_SIGNING.public_key_len());
        let ola = PqIdentity::from_identity(&identity()).unwrap();
        assert_ne!(a.fingerprint(), ola.fingerprint());
    }

    #[test]
    fn signature_binds_the_transcript() {
        let me = PqIdentity::from_identity(&identity()).unwrap();
        let (a, b) = (
            SecretKey::generate().public(),
            SecretKey::generate().public(),
        );
        let t = transcript(&[7; 32], Role::Dialer, &a, &b);
        let hello = Hello {
            public_key: me.public().to_vec(),
            signature: me.sign(&t).unwrap(),
        };
        let bytes = postcard::to_stdvec(&hello).unwrap();
        assert!(bytes.len() <= MAX_HELLO_LEN);
        assert_eq!(verify(&bytes, &t).unwrap(), me.fingerprint());
        // Another session, role or pair of identifiers: refused.
        assert!(verify(&bytes, &transcript(&[8; 32], Role::Dialer, &a, &b)).is_err());
        assert!(verify(&bytes, &transcript(&[7; 32], Role::Acceptor, &a, &b)).is_err());
        assert!(verify(&bytes, &transcript(&[7; 32], Role::Dialer, &b, &a)).is_err());
        assert!(verify(b"junk", &t).is_err());
    }

    #[test]
    fn pins_remember_the_first_key_and_refuse_another() {
        let dir = std::env::temp_dir().join(format!("szept-pins-{}", rand::random::<u64>()));
        let path = default_path(&dir);
        let peer = SecretKey::generate().public();
        let (one, two) = (Fingerprint::of(b"one"), Fingerprint::of(b"two"));

        let mut pins = Pins::load(&path).unwrap();
        assert!(pins.set_verified(&peer, true).is_err());
        assert_eq!(pins.check(&peer, &one).unwrap(), Check::Learned);
        assert_eq!(pins.check(&peer, &one).unwrap(), Check::Known);
        assert_eq!(pins.check(&peer, &two).unwrap(), Check::Mismatch);
        pins.set_verified(&peer, true).unwrap();

        let mut pins = Pins::load(&path).unwrap();
        assert_eq!(
            pins.get(&peer),
            Some(Pin {
                fingerprint: one,
                verified: true
            })
        );
        assert!(pins.remove(&peer).unwrap());
        assert!(!pins.is_pinned(&peer));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn safety_number_is_symmetric() {
        let (a, b) = (
            SecretKey::generate().public(),
            SecretKey::generate().public(),
        );
        let (ka, kb) = (Fingerprint::of(b"a"), Fingerprint::of(b"b"));
        let one = safety_number(&a, &ka, &b, Some(&kb));
        let two = safety_number(&b, &kb, &a, Some(&ka));
        assert_eq!(one, two);
        assert_eq!(one.len(), 12 * 5 + 11);
        assert_ne!(one, safety_number(&a, &ka, &b, None));
        assert_ne!(
            one,
            safety_number(&a, &ka, &b, Some(&Fingerprint::of(b"c")))
        );
    }

    #[test]
    fn fingerprint_text_round_trip() {
        let key = Fingerprint::of(b"key");
        assert_eq!(key.to_string().parse::<Fingerprint>().unwrap(), key);
        assert!("zz".parse::<Fingerprint>().is_err());
    }
}
