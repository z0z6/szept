//! Pairing by touching two phones, for the Android app.
//!
//! The app only moves bytes between NFC and these objects; the keys, the
//! checks and the state of the exchange stay in Rust (see
//! `komunikator_core::pairing`). The identity key never crosses into
//! Kotlin.

use std::sync::{Arc, Mutex};

use komunikator_core::pairing::{Card, Paired, Reader, ReaderStep};

use crate::Result;

/// The other phone, as a tap proved it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PairedPeer {
    /// Its identifier, proven with its secret key.
    pub id: String,
    /// The display name it sent, possibly empty.
    pub name: String,
    /// Six digits, "123 456", that must be the same on both screens.
    pub code: String,
}

impl From<&Paired> for PairedPeer {
    fn from(paired: &Paired) -> Self {
        Self {
            id: paired.peer.to_string(),
            name: paired.name.clone(),
            code: paired.code.clone(),
        }
    }
}

/// What the reading phone does next.
#[derive(Debug, Clone, uniffi::Enum)]
pub enum NfcStep {
    /// Send this command to the other phone and pass its answer back.
    Send { command: Vec<u8> },
    /// The tap is complete.
    Paired { peer: PairedPeer },
}

/// The phone that reads the other one, for one tap.
#[derive(uniffi::Object)]
pub struct NfcReader {
    reader: Mutex<Reader>,
    first: Vec<u8>,
}

impl NfcReader {
    pub(crate) fn new(reader: Reader, first: Vec<u8>) -> Arc<Self> {
        Arc::new(Self {
            reader: Mutex::new(reader),
            first,
        })
    }
}

#[uniffi::export]
impl NfcReader {
    /// The command that opens the exchange.
    pub fn first_command(&self) -> Vec<u8> {
        self.first.clone()
    }

    /// Takes the other phone's answer to the last command. An error ends
    /// this tap; the next tap needs a new reader.
    pub fn on_response(&self, response: Vec<u8>) -> Result<NfcStep> {
        let step = self.reader.lock().unwrap().on_response(&response)?;
        Ok(match step {
            ReaderStep::Send(command) => NfcStep::Send { command },
            ReaderStep::Paired(paired) => NfcStep::Paired {
                peer: PairedPeer::from(&paired),
            },
        })
    }

    /// The other side answered as a Szept phone with its pairing window open.
    /// A bank card or any other tag never does: only real attempts count.
    pub fn reached_peer(&self) -> bool {
        self.reader.lock().unwrap().reached_peer()
    }
}

/// The phone that answers like a contactless card, while the pairing screen
/// is open.
#[derive(uniffi::Object)]
pub struct NfcCard {
    card: Mutex<Card>,
}

impl NfcCard {
    pub(crate) fn new(card: Card) -> Arc<Self> {
        Arc::new(Self {
            card: Mutex::new(card),
        })
    }
}

#[uniffi::export]
impl NfcCard {
    /// Answers one command from the reading phone. Never fails.
    pub fn process(&self, command: Vec<u8>) -> Vec<u8> {
        self.card.lock().unwrap().process(&command)
    }

    /// The other phone, once a tap completed.
    pub fn paired(&self) -> Option<PairedPeer> {
        self.card.lock().unwrap().paired().map(PairedPeer::from)
    }

    /// Every try this window allows was used without a pairing.
    pub fn exhausted(&self) -> bool {
        self.card.lock().unwrap().exhausted()
    }

    /// A tap is under way right now.
    pub fn busy(&self) -> bool {
        self.card.lock().unwrap().busy()
    }

    /// The phones moved apart. An unfinished tap is dropped.
    pub fn deactivated(&self) {
        self.card.lock().unwrap().deactivated();
    }
}

/// A free alias, one word, from the name the other phone sent.
pub(crate) fn suggest_alias(name: &str, fallback: &str, taken: impl Fn(&str) -> bool) -> String {
    let clean = |text: &str| -> String {
        text.split_whitespace()
            .next()
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_control())
            .take(32)
            .collect()
    };
    let mut base = clean(name);
    if base.is_empty() {
        base = clean(fallback);
    }
    if base.is_empty() {
        base = "contact".to_owned();
    }
    if !taken(&base) {
        return base;
    }
    (2u32..)
        .map(|n| format!("{base}{n}"))
        .find(|alias| !taken(alias))
        .expect("some number is free")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_are_one_free_word() {
        let none = |_: &str| false;
        assert_eq!(suggest_alias("Ola Nowak", "kontakt", none), "Ola");
        assert_eq!(suggest_alias("  ", "kontakt", none), "kontakt");
        assert_eq!(suggest_alias("", "", none), "contact");
        let taken = |alias: &str| alias == "Ola" || alias == "Ola2";
        assert_eq!(suggest_alias("Ola", "kontakt", taken), "Ola3");
    }
}
