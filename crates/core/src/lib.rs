//! Core of the messenger: identity, contacts, wire protocol and networking.
//!
//! Everything a user interface needs lives here, so the terminal client and
//! the future graphical client share one implementation.

pub mod contacts;
pub mod crypto;
pub mod files;
pub mod groups;
pub mod identity;
pub mod node;
pub mod pairing;
pub mod pq;
pub mod protocol;
pub mod sealed;

pub use contacts::Contacts;
pub use groups::Groups;
pub use identity::Identity;
pub use iroh::{EndpointAddr, EndpointId, RelayUrl};
pub use node::{Alert, Event, Network, Node, Options};
pub use pq::{Pins, PqConfig, PqIdentity};
pub use protocol::{
    Content, FileOffer, GroupId, GroupInfo, Media, Member, MessageId, Outgoing, Post, Signal,
};
