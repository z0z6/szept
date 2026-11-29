//! A tap between two phones, driven exactly as the Android app does it.

use std::sync::Arc;

use komunikator_ffi::{App, NfcStep};

fn new_app(name: &str) -> Arc<App> {
    let dir = std::env::temp_dir().join(format!("komunikator-nfc-{}", rand::random::<u64>()));
    let app = App::new(dir.to_str().unwrap().to_owned(), true).unwrap();
    if !name.is_empty() {
        app.set_name(name.into()).unwrap();
    }
    app
}

#[test]
fn a_tap_pairs_two_apps_and_saves_both_contacts() {
    let ala = new_app("Ala Kowalska");
    let ola = new_app("Ola");

    // Ola's phone answers like a card, Ala's reads it.
    let card = ola.nfc_card();
    let reader = ala.nfc_reader(253).unwrap();
    let mut command = reader.first_command();
    let at_ala = loop {
        let response = card.process(command);
        match reader.on_response(response).unwrap() {
            NfcStep::Send { command: next } => command = next,
            NfcStep::Paired { peer } => break peer,
        }
    };
    let at_ola = card.paired().expect("the card saw the whole tap");

    assert_eq!(at_ala.id, ola.my_id());
    assert_eq!(at_ola.id, ala.my_id());
    assert_eq!(at_ala.code, at_ola.code);
    assert_eq!(at_ala.name, "Ola");
    assert_eq!(at_ola.name, "Ala Kowalska");

    // Both save the other under a suggested alias.
    let alias = ola.suggest_alias(at_ola.name.clone(), "kontakt".into());
    assert_eq!(alias, "Ala");
    ola.add_contact(alias, at_ola.id.clone()).unwrap();
    ala.add_contact(
        ala.suggest_alias(at_ala.name.clone(), "kontakt".into()),
        at_ala.id.clone(),
    )
    .unwrap();
    assert_eq!(ola.alias_of(ala.my_id()).as_deref(), Some("Ala"));
    assert_eq!(ala.alias_of(ola.my_id()).as_deref(), Some("Ola"));
    // The next "Ala" gets another alias.
    assert_eq!(ola.suggest_alias("Ala".into(), "kontakt".into()), "Ala2");

    // The card is spent: a further tap is refused until the screen opens again.
    let reader = ala.nfc_reader(253).unwrap();
    let refused = reader.on_response(card.process(reader.first_command()));
    assert!(refused.is_err());
}

#[test]
fn a_new_card_is_needed_after_a_failed_tap_only_for_that_tap() {
    let ala = new_app("");
    let ola = new_app("");
    let card = ola.nfc_card();

    // A tap broken off half way.
    let reader = ala.nfc_reader(253).unwrap();
    let mut command = reader.first_command();
    for _ in 0..3 {
        match reader.on_response(card.process(command)).unwrap() {
            NfcStep::Send { command: next } => command = next,
            NfcStep::Paired { .. } => unreachable!(),
        }
    }
    card.deactivated();
    assert!(!card.busy());
    assert!(reader.on_response(card.process(command)).is_err());

    // Touching again works with a new reader and the same card.
    let reader = ala.nfc_reader(253).unwrap();
    let mut command = reader.first_command();
    let peer = loop {
        match reader.on_response(card.process(command)).unwrap() {
            NfcStep::Send { command: next } => command = next,
            NfcStep::Paired { peer } => break peer,
        }
    };
    assert_eq!(peer.id, ola.my_id());
    assert_eq!(peer.name, "");
}

/// The application identifier Android routes to Szept must be the one the
/// protocol uses.
#[test]
fn the_android_service_registers_the_protocols_aid() {
    let xml = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../android/app/src/main/res/xml/apduservice.xml"
    ))
    .unwrap();
    let aid: String = komunikator_core::pairing::apdu::AID
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    assert!(xml.contains(&format!("android:name=\"{aid}\"")), "{aid}");
}
