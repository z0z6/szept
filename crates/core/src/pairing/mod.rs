//! Pairing two phones by tapping them together over NFC.
//!
//! Both phones end up with each other's identifier, and each one knows that
//! the other really holds the secret key behind it. Nothing in the exchange
//! is trusted blindly, NFC included: its range is a few centimetres, but a
//! good antenna can listen from further away, and special equipment can
//! relay or alter the traffic.
//!
//! The exchange has two layers:
//!
//! - [`handshake`]: four messages that agree on fresh keys and prove both
//!   identities. The key exchange is hybrid, X25519 combined with ML-KEM-768
//!   (FIPS 203), like Szept's connections, so a recording of a tap stays
//!   secret even for a future quantum computer. The identifiers and names
//!   travel only encrypted with ChaCha20-Poly1305, and each side signs the
//!   whole conversation with its Ed25519 identity key.
//! - [`apdu`]: the same messages cut into ISO 7816-4 commands, the language
//!   of NFC cards. One phone reads, the other answers like a contactless
//!   card (Android's host card emulation). Which one does what is chosen
//!   at random, so the people do not have to.
//!
//! What a tap cannot rule out on its own is someone in the middle who runs
//! one exchange with each phone. Against that both phones show a six-digit
//! [`Paired::code`] computed from everything that was sent. The first phone
//! commits to its last random value before it sees the other phone's
//! messages, so someone in the middle cannot try keys until the codes
//! match: the two codes agree by chance once in a million. Matching codes
//! mean both phones took part in one and the same exchange.

pub mod apdu;
pub mod handshake;

pub use apdu::{Card, Reader, ReaderStep};
use iroh::EndpointId;

/// The result of a successful tap, the same on both phones except for the
/// peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paired {
    /// The other phone's identifier, proven with its secret key.
    pub peer: EndpointId,
    /// The display name the other phone sent, possibly empty.
    pub name: String,
    /// Six digits, `"123 456"`, that both people compare on their screens.
    pub code: String,
}
