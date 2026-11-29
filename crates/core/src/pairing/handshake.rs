//! The four messages of a pairing, independent of how they travel.
//!
//! ```text
//! initiator (reader)                          responder (card)
//!   M1 = v, eI, ekI, commit = H(nI)    ──▶
//!                                       ◀──   M2 = eR, ct, nR, seal_R(idR, sigR, nameR)
//!   M3 = seal_I(nI, idI, sigI, nameI)  ──▶
//!                                       ◀──   M4 = seal_R("ok")
//! ```
//!
//! - `eI`, `eR`: fresh X25519 keys; `ekI`: a fresh ML-KEM-768 key, to which
//!   the responder encapsulates `ct`. Both shared secrets feed HKDF-SHA256,
//!   salted with the hash of the transcript, so the keys are safe while
//!   either algorithm holds.
//! - `sigR` signs the transcript up to `nR`, `sigI` signs all of it and the
//!   responder's identifier: each signature ties an identity key to this
//!   one exchange, so recorded messages are useless in another.
//! - `nI` stays secret until the responder has fixed everything it sends.
//!   That stops someone in the middle from searching for keys that make the
//!   codes on both screens agree.
//! - `M4` confirms the responder accepted, under keys only the two phones
//!   have.
//!
//! Any failure ends the exchange for good; a new tap starts from scratch
//! with new keys.

use anyhow::{Result, anyhow, bail, ensure};
use aws_lc_rs::{
    aead::{self, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{self, EphemeralPrivateKey, UnparsedPublicKey},
    digest, hkdf,
    kem::{Ciphertext, DecapsulationKey, EncapsulationKey, ML_KEM_768},
    rand::{SystemRandom, fill},
};
use iroh::{EndpointId, SecretKey, Signature};
use zeroize::Zeroizing;

use super::Paired;
use crate::{
    Identity,
    protocol::{MAX_NAME_LEN, is_name},
};

/// The version byte at the start of `M1`.
pub const VERSION: u8 = 1;

const PROLOGUE: &[u8] = b"szept/nfc-pair/v1";
const RESPONDER_SIGNS: &[u8] = b"szept/nfc-pair/v1 responder";
const INITIATOR_SIGNS: &[u8] = b"szept/nfc-pair/v1 initiator";

const X25519_LEN: usize = 32;
const EK_LEN: usize = 1184;
const CT_LEN: usize = 1088;
const RANDOM_LEN: usize = 32;
const HASH_LEN: usize = 32;
const TAG_LEN: usize = 16;
const ID_LEN: usize = 32;
const SIG_LEN: usize = Signature::LENGTH;

/// Identifier, signature, name length and the name itself.
const PAYLOAD_MIN: usize = ID_LEN + SIG_LEN + 1;
const PAYLOAD_MAX: usize = PAYLOAD_MIN + MAX_NAME_LEN;

/// `M1` always has this length.
pub const M1_LEN: usize = 1 + X25519_LEN + EK_LEN + HASH_LEN;
const M2_FIXED: usize = X25519_LEN + CT_LEN + RANDOM_LEN;

/// No pairing message is longer than this; anything longer is an attack.
pub const MAX_MESSAGE_LEN: usize = M2_FIXED + PAYLOAD_MAX + TAG_LEN;

/// The input check FIPS 203 (section 7.2) asks for before encapsulating:
/// every 12-bit coefficient of the key's vector is below q = 3329. The
/// library takes keys without it.
fn is_ml_kem_768_key(ek: &[u8]) -> bool {
    const Q: u16 = 3329;
    ek.len() == EK_LEN
        && ek[..EK_LEN - 32].chunks_exact(3).all(|b| {
            let first = u16::from(b[0]) | (u16::from(b[1] & 0x0F) << 8);
            let second = u16::from(b[1] >> 4) | (u16::from(b[2]) << 4);
            first < Q && second < Q
        })
}

/// SHA-256 over `parts`, which all have a fixed length or come last.
fn hash(parts: &[&[u8]]) -> [u8; HASH_LEN] {
    let mut context = digest::Context::new(&digest::SHA256);
    for part in parts {
        context.update(part);
    }
    let mut out = [0; HASH_LEN];
    out.copy_from_slice(context.finish().as_ref());
    out
}

fn random<const N: usize>() -> Result<Zeroizing<[u8; N]>> {
    let mut out = Zeroizing::new([0; N]);
    fill(&mut out[..]).map_err(|_| anyhow!("no randomness available"))?;
    Ok(out)
}

fn commitment(n_i: &[u8; RANDOM_LEN]) -> [u8; HASH_LEN] {
    hash(&[PROLOGUE, b" commit", n_i])
}

/// The six digits both people compare, from the hash of the whole exchange.
fn code(th3: &[u8; HASH_LEN]) -> String {
    let digest = hash(&[PROLOGUE, b" code", th3]);
    let mut first = [0; 8];
    first.copy_from_slice(&digest[..8]);
    let n = u64::from_be_bytes(first) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

/// The two directions of the exchange have separate keys.
struct Keys {
    to_initiator: LessSafeKey,
    to_responder: LessSafeKey,
}

impl Keys {
    fn derive(th1: &[u8; HASH_LEN], kem_secret: &[u8], x25519_secret: &[u8]) -> Result<Self> {
        let mut input = Zeroizing::new(Vec::with_capacity(kem_secret.len() + x25519_secret.len()));
        input.extend_from_slice(kem_secret);
        input.extend_from_slice(x25519_secret);
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, th1).extract(&input);
        let key = |info: &[u8]| -> Result<LessSafeKey> {
            let info = [PROLOGUE, info];
            let okm = prk
                .expand(&info, &aead::CHACHA20_POLY1305)
                .map_err(|_| anyhow!("cannot derive keys"))?;
            Ok(LessSafeKey::new(UnboundKey::from(okm)))
        };
        Ok(Self {
            to_initiator: key(b" to initiator")?,
            to_responder: key(b" to responder")?,
        })
    }
}

/// Each key seals at most two messages, numbered from zero.
fn nonce(counter: u8) -> Nonce {
    let mut bytes = [0; aead::NONCE_LEN];
    bytes[aead::NONCE_LEN - 1] = counter;
    Nonce::assume_unique_for_key(bytes)
}

fn seal(key: &LessSafeKey, counter: u8, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    let mut buffer = plain.to_vec();
    key.seal_in_place_append_tag(nonce(counter), Aad::from(aad), &mut buffer)
        .map_err(|_| anyhow!("cannot encrypt"))?;
    Ok(buffer)
}

fn open(key: &LessSafeKey, counter: u8, aad: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let mut buffer = Zeroizing::new(sealed.to_vec());
    let len = key
        .open_in_place(nonce(counter), Aad::from(aad), &mut buffer)
        .map_err(|_| anyhow!("the pairing message was altered or does not belong here"))?
        .len();
    buffer.truncate(len);
    Ok(buffer)
}

fn x25519(own: EphemeralPrivateKey, peer: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    agreement::agree_ephemeral(
        own,
        UnparsedPublicKey::new(&agreement::X25519, peer),
        anyhow!("bad key in the pairing message"),
        |secret| Ok(Zeroizing::new(secret.to_vec())),
    )
}

fn ephemeral() -> Result<(EphemeralPrivateKey, [u8; X25519_LEN])> {
    let private = EphemeralPrivateKey::generate(&agreement::X25519, &SystemRandom::new())
        .map_err(|_| anyhow!("cannot create a key"))?;
    let public = private
        .compute_public_key()
        .map_err(|_| anyhow!("cannot create a key"))?;
    let mut bytes = [0; X25519_LEN];
    bytes.copy_from_slice(public.as_ref());
    Ok((private, bytes))
}

/// Our name as we send it: empty unless it is a valid display name.
fn own_name(name: &str) -> String {
    let name = name.trim();
    if is_name(name) {
        name.to_owned()
    } else {
        String::new()
    }
}

/// Characters that reorder, hide or disguise text on screen: bidirectional
/// controls and invisible spaces. A name sent over NFC loses them, so it
/// cannot pose as another name in the confirmation window. Joiners stay,
/// because emoji need them.
fn deceptive(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

fn shown_name(name: &str) -> String {
    name.chars()
        .filter(|c| !deceptive(*c))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Identifier, signature and name, as sealed inside `M2` and `M3`.
fn encode_payload(id: EndpointId, signature: &Signature, name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(PAYLOAD_MIN + name.len());
    out.extend_from_slice(id.as_bytes());
    out.extend_from_slice(&signature.to_bytes());
    // `own_name` keeps names at most MAX_NAME_LEN bytes long.
    out.push(name.len() as u8);
    out.extend_from_slice(name.as_bytes());
    out
}

struct Payload {
    id: EndpointId,
    signature: Signature,
    name: String,
}

fn decode_payload(bytes: &[u8]) -> Result<Payload> {
    ensure!(
        (PAYLOAD_MIN..=PAYLOAD_MAX).contains(&bytes.len()),
        "bad pairing message"
    );
    let mut id = [0; ID_LEN];
    id.copy_from_slice(&bytes[..ID_LEN]);
    let id = EndpointId::from_bytes(&id).map_err(|_| anyhow!("bad identifier in pairing"))?;
    let mut signature = [0; SIG_LEN];
    signature.copy_from_slice(&bytes[ID_LEN..ID_LEN + SIG_LEN]);
    let name_len = usize::from(bytes[ID_LEN + SIG_LEN]);
    ensure!(bytes.len() == PAYLOAD_MIN + name_len, "bad pairing message");
    let name =
        std::str::from_utf8(&bytes[PAYLOAD_MIN..]).map_err(|_| anyhow!("bad name in pairing"))?;
    let name = shown_name(name);
    ensure!(name.is_empty() || is_name(&name), "bad name in pairing");
    Ok(Payload {
        id,
        signature: Signature::from_bytes(&signature),
        name,
    })
}

fn verify(id: &EndpointId, message: &[&[u8]], signature: &Signature) -> Result<()> {
    id.verify(&message.concat(), signature)
        .map_err(|_| anyhow!("the other phone could not prove its identifier"))
}

fn sign(secret: &SecretKey, message: &[&[u8]]) -> Signature {
    secret.sign(&message.concat())
}

/// The phone that starts the exchange: the NFC reader.
pub struct Initiator {
    secret: SecretKey,
    name: String,
    state: InitiatorState,
}

enum InitiatorState {
    SentM1 {
        x25519: EphemeralPrivateKey,
        kem: Box<DecapsulationKey>,
        n_i: Zeroizing<[u8; RANDOM_LEN]>,
        m1: Vec<u8>,
    },
    SentM3 {
        keys: Keys,
        th3: [u8; HASH_LEN],
        peer: EndpointId,
        name: String,
    },
    Finished,
}

impl Initiator {
    /// Starts an exchange and returns `M1`.
    pub fn start(identity: &Identity, name: &str) -> Result<(Self, Vec<u8>)> {
        let (x25519, e_i) = ephemeral()?;
        let kem =
            DecapsulationKey::generate(&ML_KEM_768).map_err(|_| anyhow!("cannot create a key"))?;
        let ek = kem
            .encapsulation_key()
            .and_then(|key| key.key_bytes())
            .map_err(|_| anyhow!("cannot create a key"))?;
        ensure!(ek.as_ref().len() == EK_LEN, "unexpected ML-KEM key size");
        let n_i = random::<RANDOM_LEN>()?;

        let mut m1 = Vec::with_capacity(M1_LEN);
        m1.push(VERSION);
        m1.extend_from_slice(&e_i);
        m1.extend_from_slice(ek.as_ref());
        m1.extend_from_slice(&commitment(&n_i));
        Ok((
            Self {
                secret: identity.secret_key(),
                name: own_name(name),
                state: InitiatorState::SentM1 {
                    x25519,
                    kem: Box::new(kem),
                    n_i,
                    m1: m1.clone(),
                },
            },
            m1,
        ))
    }

    /// Checks the responder's `M2` and returns `M3`.
    pub fn on_m2(&mut self, m2: &[u8]) -> Result<Vec<u8>> {
        let InitiatorState::SentM1 {
            x25519: e,
            kem,
            n_i,
            m1,
        } = std::mem::replace(&mut self.state, InitiatorState::Finished)
        else {
            bail!("unexpected pairing message");
        };
        ensure!(
            m2.len() > M2_FIXED + TAG_LEN && m2.len() <= MAX_MESSAGE_LEN,
            "bad pairing message"
        );
        let (e_r, rest) = m2.split_at(X25519_LEN);
        let (ct, rest) = rest.split_at(CT_LEN);
        let (n_r, sealed) = rest.split_at(RANDOM_LEN);

        let x25519_secret = x25519(e, e_r)?;
        let kem_secret = kem
            .decapsulate(Ciphertext::from(ct))
            .map_err(|_| anyhow!("bad key in the pairing message"))?;
        let th1 = hash(&[PROLOGUE, b" th1", &m1, e_r, ct, n_r]);
        let keys = Keys::derive(&th1, kem_secret.as_ref(), &x25519_secret)?;

        let responder = decode_payload(&open(&keys.to_initiator, 0, &th1, sealed)?)?;
        verify(
            &responder.id,
            &[RESPONDER_SIGNS, &th1],
            &responder.signature,
        )?;
        let me = self.secret.public();
        ensure!(responder.id != me, "this is your own identifier");

        let th2 = hash(&[PROLOGUE, b" th2", &th1, sealed]);
        let th3 = hash(&[PROLOGUE, b" th3", &th2, n_i.as_ref()]);
        let signature = sign(
            &self.secret,
            &[INITIATOR_SIGNS, &th3, responder.id.as_bytes()],
        );
        let mut plain = Zeroizing::new(Vec::with_capacity(RANDOM_LEN + PAYLOAD_MAX));
        plain.extend_from_slice(n_i.as_ref());
        plain.extend_from_slice(&encode_payload(me, &signature, &self.name));
        let m3 = seal(&keys.to_responder, 0, &th2, &plain)?;

        self.state = InitiatorState::SentM3 {
            keys,
            th3,
            peer: responder.id,
            name: responder.name,
        };
        Ok(m3)
    }

    /// Checks the responder's confirmation `M4`. The pairing is complete.
    pub fn on_m4(&mut self, m4: &[u8]) -> Result<Paired> {
        let InitiatorState::SentM3 {
            keys,
            th3,
            peer,
            name,
        } = std::mem::replace(&mut self.state, InitiatorState::Finished)
        else {
            bail!("unexpected pairing message");
        };
        ensure!(m4.len() <= 64, "bad pairing message");
        let ok = open(&keys.to_initiator, 1, &th3, m4)?;
        ensure!(
            ok.as_slice() == b"ok",
            "the other phone did not accept the pairing"
        );
        Ok(Paired {
            peer,
            name,
            code: code(&th3),
        })
    }
}

/// The phone that answers: the emulated NFC card.
pub struct Responder {
    secret: SecretKey,
    name: String,
    state: ResponderState,
}

enum ResponderState {
    Waiting,
    SentM2 {
        keys: Keys,
        th2: [u8; HASH_LEN],
        commitment: [u8; HASH_LEN],
    },
    Finished,
}

impl Responder {
    pub fn new(identity: &Identity, name: &str) -> Self {
        Self::with_key(identity.secret_key(), name)
    }

    pub(crate) fn with_key(secret: SecretKey, name: &str) -> Self {
        Self {
            secret,
            name: own_name(name),
            state: ResponderState::Waiting,
        }
    }

    /// Answers the initiator's `M1` with `M2`.
    pub fn on_m1(&mut self, m1: &[u8]) -> Result<Vec<u8>> {
        let ResponderState::Waiting = std::mem::replace(&mut self.state, ResponderState::Finished)
        else {
            bail!("unexpected pairing message");
        };
        ensure!(m1.len() == M1_LEN, "bad pairing message");
        ensure!(
            m1[0] == VERSION,
            "the other phone has a different version of Szept"
        );
        let e_i = &m1[1..1 + X25519_LEN];
        let ek = &m1[1 + X25519_LEN..1 + X25519_LEN + EK_LEN];
        let mut commitment = [0; HASH_LEN];
        commitment.copy_from_slice(&m1[M1_LEN - HASH_LEN..]);
        ensure!(is_ml_kem_768_key(ek), "bad key in the pairing message");

        let (x25519_key, e_r) = ephemeral()?;
        let x25519_secret = x25519(x25519_key, e_i)?;
        let (ct, kem_secret) = EncapsulationKey::new(&ML_KEM_768, ek)
            .map_err(|_| anyhow!("bad key in the pairing message"))?
            .encapsulate()
            .map_err(|_| anyhow!("bad key in the pairing message"))?;
        ensure!(
            ct.as_ref().len() == CT_LEN,
            "unexpected ML-KEM ciphertext size"
        );
        let n_r = random::<RANDOM_LEN>()?;

        let th1 = hash(&[PROLOGUE, b" th1", m1, &e_r, ct.as_ref(), n_r.as_ref()]);
        let keys = Keys::derive(&th1, kem_secret.as_ref(), &x25519_secret)?;
        let signature = sign(&self.secret, &[RESPONDER_SIGNS, &th1]);
        let payload = encode_payload(self.secret.public(), &signature, &self.name);
        let sealed = seal(&keys.to_initiator, 0, &th1, &payload)?;
        let th2 = hash(&[PROLOGUE, b" th2", &th1, &sealed]);

        let mut m2 = Vec::with_capacity(M2_FIXED + sealed.len());
        m2.extend_from_slice(&e_r);
        m2.extend_from_slice(ct.as_ref());
        m2.extend_from_slice(n_r.as_ref());
        m2.extend_from_slice(&sealed);
        self.state = ResponderState::SentM2 {
            keys,
            th2,
            commitment,
        };
        Ok(m2)
    }

    /// Checks the initiator's `M3`. Returns the confirmation `M4` to send
    /// back and the completed pairing.
    pub fn on_m3(&mut self, m3: &[u8]) -> Result<(Vec<u8>, Paired)> {
        let ResponderState::SentM2 {
            keys,
            th2,
            commitment: expected,
        } = std::mem::replace(&mut self.state, ResponderState::Finished)
        else {
            bail!("unexpected pairing message");
        };
        ensure!(
            m3.len() >= RANDOM_LEN + PAYLOAD_MIN + TAG_LEN
                && m3.len() <= RANDOM_LEN + PAYLOAD_MAX + TAG_LEN,
            "bad pairing message"
        );
        let plain = open(&keys.to_responder, 0, &th2, m3)?;
        let (n_i, payload) = plain.split_at(RANDOM_LEN);
        let mut revealed = [0; RANDOM_LEN];
        revealed.copy_from_slice(n_i);
        ensure!(
            commitment(&revealed) == expected,
            "the other phone broke its commitment"
        );
        let initiator = decode_payload(payload)?;
        let th3 = hash(&[PROLOGUE, b" th3", &th2, n_i]);
        let me = self.secret.public();
        verify(
            &initiator.id,
            &[INITIATOR_SIGNS, &th3, me.as_bytes()],
            &initiator.signature,
        )?;
        ensure!(initiator.id != me, "this is your own identifier");

        let m4 = seal(&keys.to_initiator, 1, &th3, b"ok")?;
        Ok((
            m4,
            Paired {
                peer: initiator.id,
                name: initiator.name,
                code: code(&th3),
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity() -> Identity {
        Identity::in_memory()
    }

    fn pair(a: &Identity, b: &Identity) -> Result<(Paired, Paired)> {
        let (mut initiator, m1) = Initiator::start(a, "Ala")?;
        let mut responder = Responder::new(b, "Ola Nowak");
        let m2 = responder.on_m1(&m1)?;
        let m3 = initiator.on_m2(&m2)?;
        let (m4, at_responder) = responder.on_m3(&m3)?;
        let at_initiator = initiator.on_m4(&m4)?;
        Ok((at_initiator, at_responder))
    }

    #[test]
    fn both_sides_learn_each_other_and_the_same_code() {
        let (a, b) = (identity(), identity());
        let (at_a, at_b) = pair(&a, &b).unwrap();
        assert_eq!(at_a.peer, b.id());
        assert_eq!(at_b.peer, a.id());
        assert_eq!(at_a.name, "Ola Nowak");
        assert_eq!(at_b.name, "Ala");
        assert_eq!(at_a.code, at_b.code);
        assert_eq!(at_a.code.len(), 7);
        assert!(
            at_a.code
                .chars()
                .filter(|c| *c != ' ')
                .all(|c| c.is_ascii_digit())
        );
    }

    #[test]
    fn message_sizes_are_what_the_transport_expects() {
        let (a, b) = (identity(), identity());
        let (_initiator, m1) = Initiator::start(&a, "").unwrap();
        assert_eq!(m1.len(), M1_LEN);
        let m2 = Responder::new(&b, &"x".repeat(MAX_NAME_LEN))
            .on_m1(&m1)
            .unwrap();
        assert_eq!(m2.len(), MAX_MESSAGE_LEN);
    }

    #[test]
    fn every_exchange_has_fresh_keys_and_codes() {
        let (a, b) = (identity(), identity());
        let codes: std::collections::HashSet<_> =
            (0..8).map(|_| pair(&a, &b).unwrap().0.code).collect();
        assert!(codes.len() > 1);
    }

    #[test]
    fn a_flipped_bit_anywhere_breaks_the_exchange() {
        let (a, b) = (identity(), identity());
        // In M1: the responder's answer no longer fits what the initiator sent.
        for position in [0, 5, 100, M1_LEN - 1] {
            let (mut initiator, mut m1) = Initiator::start(&a, "Ala").unwrap();
            m1[position] ^= 1;
            let mut responder = Responder::new(&b, "Ola");
            let result = responder
                .on_m1(&m1)
                .and_then(|m2| initiator.on_m2(&m2))
                .and_then(|m3| responder.on_m3(&m3));
            assert!(result.is_err(), "M1 byte {position}");
        }
        // In M2 and M3.
        for target in [2, 3, 4] {
            let (mut initiator, m1) = Initiator::start(&a, "Ala").unwrap();
            let mut responder = Responder::new(&b, "Ola");
            let mut m2 = responder.on_m1(&m1).unwrap();
            if target == 2 {
                let last = m2.len() - 1;
                m2[last] ^= 1;
                assert!(initiator.on_m2(&m2).is_err());
                continue;
            }
            let mut m3 = initiator.on_m2(&m2).unwrap();
            if target == 3 {
                m3[10] ^= 1;
                assert!(responder.on_m3(&m3).is_err());
                continue;
            }
            let (mut m4, _) = responder.on_m3(&m3).unwrap();
            m4[0] ^= 1;
            assert!(initiator.on_m4(&m4).is_err());
        }
    }

    #[test]
    fn recorded_messages_are_useless_later() {
        let (a, b) = (identity(), identity());
        let (mut initiator, m1) = Initiator::start(&a, "Ala").unwrap();
        let mut responder = Responder::new(&b, "Ola");
        let m2 = responder.on_m1(&m1).unwrap();
        let m3 = initiator.on_m2(&m2).unwrap();

        // Replaying M1 and M3 to the same phone in a new exchange fails,
        // because it answers with new keys.
        let mut again = Responder::new(&b, "Ola");
        again.on_m1(&m1).unwrap();
        assert!(again.on_m3(&m3).is_err());

        // A message cannot be fed twice to the same exchange either.
        assert!(responder.on_m1(&m1).is_err());
        assert!(initiator.on_m2(&m2).is_err());
    }

    /// Mallory sits between Ala and Ola and runs one exchange with each.
    /// Each phone ends up with Mallory's identifier and the codes differ.
    #[test]
    fn someone_in_the_middle_shows_up_in_the_codes() {
        let (ala, ola, mallory) = (identity(), identity(), identity());
        let (mut ala_side, m1) = Initiator::start(&ala, "Ala").unwrap();
        let mut mallory_to_ala = Responder::new(&mallory, "Ola");
        let (mut mallory_to_ola, m1_fake) = Initiator::start(&mallory, "Ala").unwrap();
        let mut ola_side = Responder::new(&ola, "Ola");

        let m2_fake = mallory_to_ala.on_m1(&m1).unwrap();
        let m2 = ola_side.on_m1(&m1_fake).unwrap();
        let m3 = ala_side.on_m2(&m2_fake).unwrap();
        let m3_fake = mallory_to_ola.on_m2(&m2).unwrap();
        let (m4_fake, at_mallory) = mallory_to_ala.on_m3(&m3).unwrap();
        let (m4, at_ola) = ola_side.on_m3(&m3_fake).unwrap();
        let at_ala = ala_side.on_m4(&m4_fake).unwrap();
        mallory_to_ola.on_m4(&m4).unwrap();

        assert_eq!(at_ala.peer, mallory.id());
        assert_eq!(at_ola.peer, mallory.id());
        assert_eq!(at_mallory.peer, ala.id());
        assert_ne!(at_ala.code, at_ola.code);
    }

    /// Simply passing messages along between the phones cannot be used to
    /// swap in another identity: the signatures and the encryption hold.
    #[test]
    fn swapping_messages_between_exchanges_fails() {
        let (ala, ola, mallory) = (identity(), identity(), identity());
        let (mut ala_side, m1) = Initiator::start(&ala, "Ala").unwrap();
        let mut ola_side = Responder::new(&ola, "Ola");
        let m2 = ola_side.on_m1(&m1).unwrap();
        let m3 = ala_side.on_m2(&m2).unwrap();

        // Mallory's own M3, from an exchange of hers with Ola's M2.
        let (mut mallory_side, _) = Initiator::start(&mallory, "Ala").unwrap();
        let m3_mallory = mallory_side.on_m2(&m2);
        // Her M1 had another key, so Ola's M2 does not even open for her.
        assert!(m3_mallory.is_err());
        // And Ola accepts only the real M3.
        ola_side.on_m3(&m3).unwrap();
    }

    #[test]
    fn a_phone_cannot_pair_with_itself() {
        let a = identity();
        assert!(pair(&a, &a).is_err());
    }

    #[test]
    fn names_are_checked() {
        assert_eq!(own_name("  Ala  "), "Ala");
        assert_eq!(own_name("bad\u{7}name"), "");
        assert_eq!(own_name(&"x".repeat(MAX_NAME_LEN + 1)), "");
        let (a, b) = (identity(), identity());
        let (mut initiator, m1) = Initiator::start(&a, "").unwrap();
        let m2 = Responder::new(&b, "").on_m1(&m1).unwrap();
        initiator.on_m2(&m2).unwrap();
    }

    #[test]
    fn deceptive_characters_leave_the_shown_name() {
        assert_eq!(shown_name("Ola\u{202E}kawoN"), "OlakawoN");
        assert_eq!(shown_name("\u{200B}Ala\u{FEFF}"), "Ala");
        assert_eq!(shown_name("👩\u{200D}💻 Ada"), "👩\u{200D}💻 Ada");
        // Over the air, too.
        let (a, b) = (identity(), identity());
        let (mut initiator, m1) = Initiator::start(&a, "\u{202E}Ala").unwrap();
        let mut responder = Responder::new(&b, "Ola\u{202E}x");
        let m2 = responder.on_m1(&m1).unwrap();
        let m3 = initiator.on_m2(&m2).unwrap();
        let (m4, at_responder) = responder.on_m3(&m3).unwrap();
        assert_eq!(initiator.on_m4(&m4).unwrap().name, "Olax");
        assert_eq!(at_responder.name, "Ala");
    }

    #[test]
    fn ml_kem_keys_get_the_fips_203_check() {
        let kem = DecapsulationKey::generate(&ML_KEM_768).unwrap();
        let ek = kem.encapsulation_key().unwrap().key_bytes().unwrap();
        assert!(is_ml_kem_768_key(ek.as_ref()));
        // Coefficients of 4095, at or above q: the library alone takes it.
        assert!(EncapsulationKey::new(&ML_KEM_768, &[0xFF; EK_LEN]).is_ok());
        assert!(!is_ml_kem_768_key(&[0xFF; EK_LEN]));
        // Exactly q in one coefficient.
        let mut bad = ek.as_ref().to_vec();
        bad[0] = 0x01;
        bad[1] = (bad[1] & 0xF0) | 0x0D;
        assert!(!is_ml_kem_768_key(&bad));

        let (a, b) = (identity(), identity());
        let (_initiator, mut m1) = Initiator::start(&a, "").unwrap();
        m1[1 + X25519_LEN..1 + X25519_LEN + EK_LEN - 32].fill(0xFF);
        assert!(Responder::new(&b, "").on_m1(&m1).is_err());
    }

    #[test]
    fn short_and_long_messages_are_rejected() {
        let (a, b) = (identity(), identity());
        let (mut initiator, m1) = Initiator::start(&a, "").unwrap();
        assert!(Responder::new(&b, "").on_m1(&m1[..M1_LEN - 1]).is_err());
        let mut long = m1.clone();
        long.push(0);
        assert!(Responder::new(&b, "").on_m1(&long).is_err());
        assert!(initiator.on_m2(&[0; MAX_MESSAGE_LEN + 1]).is_err());
    }
}
