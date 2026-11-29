//! Carries the pairing over NFC as ISO 7816-4 commands (APDUs).
//!
//! Android lets an app answer like a contactless card (host card emulation)
//! and lets another phone talk to it like a card reader, one command and one
//! answer at a time. The reader always speaks first, so it is the initiator
//! of the [`handshake`](super::handshake) and the card is the responder.
//!
//! - `SELECT` with Szept's application identifier ([`AID`]) opens a new
//!   exchange. The card answers with [`HELLO`] and its protocol version.
//! - `PUT` (`80 10`) carries one piece of a message. `P1` bit 0 says more
//!   pieces follow, `P2` numbers the pieces from zero. The card answers the
//!   last piece with the start of its reply.
//! - `GET RESPONSE` (`00 C0`) fetches the rest of a reply, while the card
//!   answers with status `61 xx`.
//!
//! The pieces are short enough for every phone, without the extended length
//! APDUs that not all of them support. The card answers only while the
//! pairing screen is open, never twice to the same exchange, and drops an
//! exchange that does not finish within [`EXCHANGE_TIMEOUT`].

use std::time::{Duration, Instant};

use anyhow::{Result, bail, ensure};

use super::{
    Paired,
    handshake::{Initiator, MAX_MESSAGE_LEN, Responder, VERSION},
};
use crate::Identity;

/// Szept's application identifier: a proprietary one (`F0`), then "SZEPT"
/// and the version.
pub const AID: [u8; 7] = [0xF0, 0x53, 0x5A, 0x45, 0x50, 0x54, 0x01];

/// The card's answer to `SELECT`: a greeting, then the protocol version.
pub const HELLO: [u8; 6] = [b'S', b'Z', b'E', b'P', b'T', VERSION];

/// The most commands one exchange may take; a real one needs about 16.
const MAX_COMMANDS: u32 = 64;

/// The largest piece of a message in one APDU.
pub const MAX_CHUNK: usize = 240;

/// How long one exchange may take, from `SELECT` to the confirmation. A tap
/// takes well under a second.
pub const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(10);

/// How many exchanges one card takes before it needs a new pairing window.
/// Someone in the middle who restarts exchanges hoping for matching codes
/// gets this many tries, each with a one-in-a-million chance. The reading
/// side has the same limit in the app.
pub const MAX_EXCHANGES: u32 = 5;

const CLA_ISO: u8 = 0x00;
const CLA_SZEPT: u8 = 0x80;
const INS_SELECT: u8 = 0xA4;
const INS_PUT: u8 = 0x10;
const INS_GET_RESPONSE: u8 = 0xC0;
const P1_MORE: u8 = 0x01;

/// Status words.
pub const SW_OK: [u8; 2] = [0x90, 0x00];
const SW1_MORE: u8 = 0x61;
pub const SW_NOT_READY: [u8; 2] = [0x69, 0x85];
const SW_BAD_DATA: [u8; 2] = [0x6A, 0x80];
const SW_NOT_FOUND: [u8; 2] = [0x6A, 0x82];
const SW_WRONG_LENGTH: [u8; 2] = [0x67, 0x00];
const SW_BAD_INS: [u8; 2] = [0x6D, 0x00];
const SW_BAD_CLA: [u8; 2] = [0x6E, 0x00];

/// The `SELECT` command for Szept's application.
pub fn select_command() -> Vec<u8> {
    let mut apdu = vec![CLA_ISO, INS_SELECT, 0x04, 0x00, AID.len() as u8];
    apdu.extend_from_slice(&AID);
    apdu.push(0x00);
    apdu
}

/// Cuts `message` into `PUT` commands.
fn put_commands(message: &[u8], chunk: usize) -> Vec<Vec<u8>> {
    let pieces: Vec<&[u8]> = message.chunks(chunk).collect();
    let last = pieces.len().saturating_sub(1);
    pieces
        .into_iter()
        .enumerate()
        .map(|(index, piece)| {
            let more = if index < last { P1_MORE } else { 0 };
            let mut apdu = vec![CLA_SZEPT, INS_PUT, more, index as u8, piece.len() as u8];
            apdu.extend_from_slice(piece);
            apdu.push(0x00);
            apdu
        })
        .collect()
}

fn get_response_command() -> Vec<u8> {
    vec![CLA_ISO, INS_GET_RESPONSE, 0x00, 0x00, 0x00]
}

/// What the reader does next.
#[derive(Debug)]
pub enum ReaderStep {
    /// Send this command and pass the answer to [`Reader::on_response`].
    Send(Vec<u8>),
    /// The pairing is complete.
    Paired(Paired),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expect {
    Hello,
    M2,
    M4,
    Nothing,
}

/// The phone that reads the other one.
pub struct Reader {
    handshake: Initiator,
    chunk: usize,
    /// The `PUT` commands of the message being sent, last one first.
    pending: Vec<Vec<u8>>,
    /// The part of the card's reply received so far.
    reply: Vec<u8>,
    expect: Expect,
    m1: Option<Vec<u8>>,
    started: Instant,
    commands: u32,
    reached: bool,
}

impl Reader {
    /// Starts an exchange. `max_transceive` is the longest command the NFC
    /// link takes, as Android reports it. Returns the reader and the first
    /// command to send.
    pub fn start(
        identity: &Identity,
        name: &str,
        max_transceive: usize,
    ) -> Result<(Self, Vec<u8>)> {
        // Header, length and expected length take six bytes.
        let chunk = max_transceive.saturating_sub(6).min(MAX_CHUNK);
        ensure!(
            chunk >= 32,
            "this NFC connection is too limited for pairing"
        );
        let (handshake, m1) = Initiator::start(identity, name)?;
        Ok((
            Self {
                handshake,
                chunk,
                pending: Vec::new(),
                reply: Vec::new(),
                expect: Expect::Hello,
                m1: Some(m1),
                started: Instant::now(),
                commands: 1,
                reached: false,
            },
            select_command(),
        ))
    }

    fn send_message(&mut self, message: &[u8]) -> ReaderStep {
        self.pending = put_commands(message, self.chunk);
        self.pending.reverse();
        self.reply.clear();
        ReaderStep::Send(self.pending.pop().expect("a message is never empty"))
    }

    /// The other side answered as a Szept phone with its pairing window
    /// open. Anything else touched (a bank card, a transit pass) never gets
    /// this far, so only real attempts count against a limit.
    pub fn reached_peer(&self) -> bool {
        self.reached
    }

    /// Takes the card's answer to the last command.
    pub fn on_response(&mut self, response: &[u8]) -> Result<ReaderStep> {
        let result = self.step(response);
        if result.is_err() {
            self.expect = Expect::Nothing;
        }
        result
    }

    fn step(&mut self, response: &[u8]) -> Result<ReaderStep> {
        ensure!(
            self.started.elapsed() < EXCHANGE_TIMEOUT,
            "the pairing took too long"
        );
        self.commands += 1;
        ensure!(self.commands <= MAX_COMMANDS, "the pairing took too long");
        ensure!(response.len() >= 2, "the other phone sent a broken answer");
        let (data, status) = response.split_at(response.len() - 2);
        let status = [status[0], status[1]];
        if status == SW_NOT_READY {
            bail!("the other phone is not in pairing mode");
        }
        if status == SW_NOT_FOUND {
            bail!("the other phone has no Szept pairing");
        }

        if self.expect == Expect::Hello {
            ensure!(
                status == SW_OK && data.len() == HELLO.len() && data[..5] == HELLO[..5],
                "the other phone has no Szept pairing"
            );
            ensure!(
                data[5] == VERSION,
                "the other phone has a different version of Szept"
            );
            self.expect = Expect::M2;
            self.reached = true;
            let m1 = self.m1.take().expect("M1 is sent once");
            return Ok(self.send_message(&m1));
        }
        ensure!(self.expect != Expect::Nothing, "the pairing has ended");

        // Answers to all but the last piece only acknowledge it.
        if let Some(next) = self.pending.pop() {
            ensure!(
                status == SW_OK && data.is_empty(),
                "the other phone rejected the pairing"
            );
            return Ok(ReaderStep::Send(next));
        }

        ensure!(
            self.reply.len() + data.len() <= MAX_MESSAGE_LEN,
            "the other phone sent too much"
        );
        self.reply.extend_from_slice(data);
        if status[0] == SW1_MORE {
            // "More" with nothing in it would go round forever.
            ensure!(!data.is_empty(), "the other phone sent a broken answer");
            return Ok(ReaderStep::Send(get_response_command()));
        }
        ensure!(status == SW_OK, "the other phone rejected the pairing");

        let reply = std::mem::take(&mut self.reply);
        match self.expect {
            Expect::M2 => {
                let m3 = self.handshake.on_m2(&reply)?;
                self.expect = Expect::M4;
                Ok(self.send_message(&m3))
            }
            Expect::M4 => {
                let paired = self.handshake.on_m4(&reply)?;
                self.expect = Expect::Nothing;
                Ok(ReaderStep::Paired(paired))
            }
            Expect::Hello | Expect::Nothing => bail!("the pairing has ended"),
        }
    }
}

/// One exchange on the card side, from `SELECT` on.
struct Exchange {
    handshake: Responder,
    started: Instant,
    /// The message coming in, piece by piece.
    incoming: Vec<u8>,
    next_piece: u8,
    /// The reply going out and how much of it was sent.
    outgoing: Vec<u8>,
    sent: usize,
    /// `M1` was answered; the next message is `M3`.
    answered_m1: bool,
}

/// The phone that answers like a contactless card.
pub struct Card {
    secret: iroh::SecretKey,
    name: String,
    exchange: Option<Exchange>,
    paired: Option<Paired>,
    exchanges: u32,
}

impl Card {
    pub fn new(identity: &Identity, name: &str) -> Self {
        Self {
            secret: identity.secret_key(),
            name: name.to_owned(),
            exchange: None,
            paired: None,
            exchanges: 0,
        }
    }

    /// The completed pairing, once there is one. After it the card answers
    /// nothing more.
    pub fn paired(&self) -> Option<&Paired> {
        self.paired.as_ref()
    }

    /// No pairing came of [`MAX_EXCHANGES`] tries: the card answers nothing
    /// more until a new window opens.
    pub fn exhausted(&self) -> bool {
        self.paired.is_none() && self.exchanges >= MAX_EXCHANGES && self.exchange.is_none()
    }

    /// An exchange is under way: the phones are touching.
    pub fn busy(&self) -> bool {
        self.exchange
            .as_ref()
            .is_some_and(|exchange| exchange.started.elapsed() < EXCHANGE_TIMEOUT)
    }

    /// The NFC link went away. An unfinished exchange is dropped.
    pub fn deactivated(&mut self) {
        self.exchange = None;
    }

    /// Answers one command. Never fails: errors become status words and end
    /// the exchange.
    pub fn process(&mut self, apdu: &[u8]) -> Vec<u8> {
        match self.answer(apdu) {
            Ok(response) => response,
            Err(status) => {
                self.exchange = None;
                status.to_vec()
            }
        }
    }

    fn answer(&mut self, apdu: &[u8]) -> std::result::Result<Vec<u8>, [u8; 2]> {
        if apdu.len() < 4 {
            return Err(SW_WRONG_LENGTH);
        }
        let (cla, ins, p1, p2) = (apdu[0], apdu[1], apdu[2], apdu[3]);
        match (cla, ins) {
            (CLA_ISO, INS_SELECT) => self.select(apdu),
            (CLA_SZEPT, INS_PUT) => self.put(apdu, p1, p2),
            (CLA_ISO, INS_GET_RESPONSE) => self.get_response(),
            (CLA_ISO | CLA_SZEPT, _) => Err(SW_BAD_INS),
            _ => Err(SW_BAD_CLA),
        }
    }

    fn select(&mut self, apdu: &[u8]) -> std::result::Result<Vec<u8>, [u8; 2]> {
        let data = body(apdu)?;
        if apdu[2] != 0x04 || data != AID {
            return Err(SW_NOT_FOUND);
        }
        if self.paired.is_some() || self.exchanges >= MAX_EXCHANGES {
            return Err(SW_NOT_READY);
        }
        self.exchanges += 1;
        // A new tap always starts afresh, with new keys.
        self.exchange = Some(Exchange {
            handshake: Responder::with_key(self.secret.clone(), &self.name),
            started: Instant::now(),
            incoming: Vec::new(),
            next_piece: 0,
            outgoing: Vec::new(),
            sent: 0,
            answered_m1: false,
        });
        let mut response = HELLO.to_vec();
        response.extend_from_slice(&SW_OK);
        Ok(response)
    }

    fn live_exchange(&mut self) -> std::result::Result<&mut Exchange, [u8; 2]> {
        match &mut self.exchange {
            Some(exchange) if exchange.started.elapsed() < EXCHANGE_TIMEOUT => Ok(exchange),
            _ => Err(SW_NOT_READY),
        }
    }

    fn put(&mut self, apdu: &[u8], p1: u8, p2: u8) -> std::result::Result<Vec<u8>, [u8; 2]> {
        let data = body(apdu)?;
        let exchange = self.live_exchange()?;
        // A new message only once the last reply went out in full.
        if p2 != exchange.next_piece || exchange.sent < exchange.outgoing.len() {
            return Err(SW_BAD_DATA);
        }
        if exchange.incoming.len() + data.len() > MAX_MESSAGE_LEN {
            return Err(SW_WRONG_LENGTH);
        }
        exchange.incoming.extend_from_slice(data);
        if p1 & P1_MORE != 0 {
            exchange.next_piece = exchange.next_piece.checked_add(1).ok_or(SW_WRONG_LENGTH)?;
            return Ok(SW_OK.to_vec());
        }

        let message = std::mem::take(&mut exchange.incoming);
        exchange.next_piece = 0;
        let mut paired = None;
        exchange.outgoing = if exchange.answered_m1 {
            let (m4, done) = exchange
                .handshake
                .on_m3(&message)
                .map_err(|_| SW_BAD_DATA)?;
            paired = Some(done);
            m4
        } else {
            exchange.answered_m1 = true;
            exchange
                .handshake
                .on_m1(&message)
                .map_err(|_| SW_BAD_DATA)?
        };
        exchange.sent = 0;
        let response = next_piece(exchange);
        if paired.is_some() {
            self.paired = paired;
        }
        Ok(response)
    }

    fn get_response(&mut self) -> std::result::Result<Vec<u8>, [u8; 2]> {
        let exchange = self.live_exchange()?;
        if exchange.sent >= exchange.outgoing.len() {
            return Err(SW_BAD_DATA);
        }
        Ok(next_piece(exchange))
    }
}

/// The next piece of the card's reply, with `61 xx` while more remains.
fn next_piece(exchange: &mut Exchange) -> Vec<u8> {
    let end = (exchange.sent + MAX_CHUNK).min(exchange.outgoing.len());
    let mut response = exchange.outgoing[exchange.sent..end].to_vec();
    exchange.sent = end;
    let left = exchange.outgoing.len() - end;
    if left == 0 {
        response.extend_from_slice(&SW_OK);
    } else {
        // `61 00` means 256 bytes or more.
        response.extend_from_slice(&[SW1_MORE, u8::try_from(left).unwrap_or(0)]);
    }
    response
}

/// The data of a command with `Lc`, which may end with `Le`.
fn body(apdu: &[u8]) -> std::result::Result<&[u8], [u8; 2]> {
    let Some(&lc) = apdu.get(4) else {
        return Err(SW_WRONG_LENGTH);
    };
    let lc = usize::from(lc);
    // Extended lengths start with a zero `Lc`; Szept never sends them.
    if lc == 0 || !(apdu.len() == 5 + lc || apdu.len() == 6 + lc) {
        return Err(SW_WRONG_LENGTH);
    }
    Ok(&apdu[5..5 + lc])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a whole tap, counting the commands.
    fn tap(reader: &mut Reader, first: Vec<u8>, card: &mut Card) -> Result<(Paired, usize)> {
        let mut command = first;
        let mut count = 0;
        loop {
            count += 1;
            assert!(command.len() <= MAX_CHUNK + 6, "command too long");
            let response = card.process(&command);
            assert!(response.len() <= MAX_CHUNK + 2, "response too long");
            match reader.on_response(&response)? {
                ReaderStep::Send(next) => command = next,
                ReaderStep::Paired(paired) => return Ok((paired, count)),
            }
            assert!(count < 100, "the exchange does not end");
        }
    }

    #[test]
    fn a_tap_pairs_both_phones() {
        for max_transceive in [38, 64, 253, 261, 1000] {
            let (a, b) = (Identity::in_memory(), Identity::in_memory());
            let (mut reader, first) = Reader::start(&a, "Ala", max_transceive).unwrap();
            let mut card = Card::new(&b, "Ola");
            let (at_reader, count) = tap(&mut reader, first, &mut card).unwrap();
            let at_card = card.paired().unwrap();
            assert_eq!(at_reader.peer, b.id());
            assert_eq!(at_card.peer, a.id());
            assert_eq!(at_reader.name, "Ola");
            assert_eq!(at_card.name, "Ala");
            assert_eq!(at_reader.code, at_card.code);
            if max_transceive >= 253 {
                // A short tap: SELECT, six pieces of M1, six of M2, two
                // pieces of M3 and the reply M4.
                assert!(count <= 16, "{count} commands");
            }
        }
    }

    #[test]
    fn the_card_answers_nothing_before_select_or_after_pairing() {
        let (a, b) = (Identity::in_memory(), Identity::in_memory());
        let mut card = Card::new(&b, "Ola");
        assert_eq!(
            card.process(&[CLA_SZEPT, INS_PUT, 0, 0, 1, 0]),
            SW_NOT_READY
        );
        assert_eq!(card.process(&get_response_command()), SW_NOT_READY);

        let (mut reader, first) = Reader::start(&a, "Ala", 253).unwrap();
        tap(&mut reader, first, &mut card).unwrap();
        assert_eq!(card.process(&select_command()), SW_NOT_READY);
    }

    #[test]
    fn other_applications_and_broken_commands_are_refused() {
        let b = Identity::in_memory();
        let mut card = Card::new(&b, "Ola");
        let mut other = select_command();
        other[5] = 0xA0;
        assert_eq!(card.process(&other), SW_NOT_FOUND);
        assert_eq!(card.process(&[0x00]), SW_WRONG_LENGTH);
        assert_eq!(card.process(&[0x00, 0xB0, 0, 0, 0]), SW_BAD_INS);
        assert_eq!(card.process(&[0x90, 0x10, 0, 0, 0]), SW_BAD_CLA);
        // Length bytes that do not match the data.
        let mut select = select_command();
        select[4] = 20;
        assert_eq!(card.process(&select), SW_WRONG_LENGTH);
    }

    #[test]
    fn out_of_order_or_oversized_pieces_end_the_exchange() {
        let b = Identity::in_memory();
        let mut card = Card::new(&b, "Ola");
        card.process(&select_command());
        assert_eq!(
            card.process(&[CLA_SZEPT, INS_PUT, P1_MORE, 3, 1, 0]),
            SW_BAD_DATA
        );
        // The exchange is gone: even a correct piece is refused now.
        assert_eq!(
            card.process(&[CLA_SZEPT, INS_PUT, P1_MORE, 0, 1, 0]),
            SW_NOT_READY
        );

        card.process(&select_command());
        let piece = [0u8; 200];
        let mut status = SW_OK.to_vec();
        for index in 0..=u8::MAX {
            let mut apdu = vec![CLA_SZEPT, INS_PUT, P1_MORE, index, piece.len() as u8];
            apdu.extend_from_slice(&piece);
            status = card.process(&apdu);
            if status != SW_OK {
                break;
            }
        }
        assert_eq!(status, SW_WRONG_LENGTH);
    }

    #[test]
    fn a_damaged_message_ends_the_exchange_but_a_new_tap_works() {
        let (a, b) = (Identity::in_memory(), Identity::in_memory());
        let mut card = Card::new(&b, "Ola");
        let (mut reader, first) = Reader::start(&a, "Ala", 253).unwrap();
        let mut command = first;
        let mut sent = 0;
        let failed = loop {
            sent += 1;
            if sent == 4 {
                // A piece of M1, altered on the way.
                let last = command.len() - 2;
                command[last] ^= 0xFF;
            }
            let response = card.process(&command);
            match reader.on_response(&response) {
                Ok(ReaderStep::Send(next)) => command = next,
                Ok(ReaderStep::Paired(_)) => break false,
                Err(_) => break true,
            }
        };
        assert!(failed);
        assert!(card.paired().is_none());

        let (mut reader, first) = Reader::start(&a, "Ala", 253).unwrap();
        tap(&mut reader, first, &mut card).unwrap();
        assert!(card.paired().is_some());
    }

    #[test]
    fn a_card_takes_a_limited_number_of_exchanges() {
        let b = Identity::in_memory();
        let mut card = Card::new(&b, "Ola");
        for _ in 0..MAX_EXCHANGES {
            assert!(card.process(&select_command()).ends_with(&SW_OK));
            card.deactivated();
        }
        assert_eq!(card.process(&select_command()), SW_NOT_READY);
        assert!(card.exhausted());
    }

    #[test]
    fn only_a_szept_phone_counts_as_reached() {
        let (a, b) = (Identity::in_memory(), Identity::in_memory());
        let (mut reader, first) = Reader::start(&a, "Ala", 253).unwrap();
        assert!(!reader.reached_peer());
        // A bank card knows no Szept: "no such application".
        assert!(reader.on_response(&SW_NOT_FOUND).is_err());
        assert!(!reader.reached_peer());

        let (mut reader, _) = Reader::start(&a, "Ala", 253).unwrap();
        let mut card = Card::new(&b, "Ola");
        reader.on_response(&card.process(&first)).unwrap();
        assert!(reader.reached_peer());
    }

    #[test]
    fn a_reader_meeting_a_phone_outside_pairing_stops() {
        let a = Identity::in_memory();
        let (mut reader, _) = Reader::start(&a, "Ala", 253).unwrap();
        assert!(reader.on_response(&SW_NOT_READY).is_err());
        assert!(reader.on_response(&SW_OK).is_err());
    }

    #[test]
    fn reader_refuses_a_flood_of_data() {
        let (a, b) = (Identity::in_memory(), Identity::in_memory());
        let (mut reader, first) = Reader::start(&a, "Ala", 253).unwrap();
        let mut card = Card::new(&b, "Ola");
        // Through M1.
        let mut command = first;
        loop {
            let response = card.process(&command);
            // The answer to the last piece of M1 starts M2.
            if response.len() > 2 && response[response.len() - 2] == SW1_MORE {
                break;
            }
            match reader.on_response(&response).unwrap() {
                ReaderStep::Send(next) => command = next,
                ReaderStep::Paired(_) => unreachable!(),
            }
        }
        // A card that never stops sending "more".
        let mut flood = vec![0u8; MAX_CHUNK];
        flood.extend_from_slice(&[SW1_MORE, 0]);
        let mut failed = false;
        for _ in 0..20 {
            if reader.on_response(&flood).is_err() {
                failed = true;
                break;
            }
        }
        assert!(failed);
    }

    #[test]
    fn empty_more_answers_do_not_loop_the_reader() {
        let (a, b) = (Identity::in_memory(), Identity::in_memory());
        let (mut reader, first) = Reader::start(&a, "Ala", 253).unwrap();
        let mut card = Card::new(&b, "Ola");
        let mut command = first;
        loop {
            let response = card.process(&command);
            if response.len() > 2 && response[response.len() - 2] == SW1_MORE {
                break;
            }
            match reader.on_response(&response).unwrap() {
                ReaderStep::Send(next) => command = next,
                ReaderStep::Paired(_) => unreachable!(),
            }
        }
        assert!(reader.on_response(&[SW1_MORE, 0]).is_err());
    }

    #[test]
    fn select_is_well_formed() {
        let select = select_command();
        assert_eq!(&select[..5], &[0x00, 0xA4, 0x04, 0x00, 7]);
        assert_eq!(body(&select).unwrap(), AID);
    }
}
