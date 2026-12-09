//! Post-quantum authentication between real nodes on the loopback interface.

use std::{
    net::Ipv4Addr,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use komunikator_core::{
    Alert, EndpointAddr, Event, Identity, Network, Node, Options, Outgoing, Pins, PqConfig,
    PqIdentity, identity,
    pq::{self, Fingerprint},
};
use tokio::{sync::mpsc::Receiver, time::timeout};

const WAIT: Duration = Duration::from_secs(20);

fn temp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("komunikator-pq-test-{}", rand::random::<u64>()))
}

fn new_identity() -> Identity {
    Identity::create(&identity::default_path(&temp_dir())).unwrap()
}

fn pq_config(identity: &Identity) -> PqConfig {
    PqConfig {
        identity: Arc::new(PqIdentity::from_identity(identity).unwrap()),
        pins: Arc::new(Mutex::new(
            Pins::load(&pq::default_path(&temp_dir())).unwrap(),
        )),
    }
}

fn with_pq(config: &PqConfig) -> Options {
    Options {
        pq: Some(config.clone()),
        ..Options::default()
    }
}

fn loopback(node: &Node) -> EndpointAddr {
    let port = node
        .bound_sockets()
        .into_iter()
        .find(|socket| socket.is_ipv4())
        .expect("node listens on IPv4")
        .port();
    EndpointAddr::new(node.id()).with_ip_addr((Ipv4Addr::LOCALHOST, port).into())
}

async fn next(events: &mut Receiver<Event>) -> Event {
    timeout(WAIT, events.recv())
        .await
        .expect("timed out waiting for an event")
        .expect("event stream ended")
}

#[tokio::test]
async fn both_sides_prove_and_remember_their_keys() {
    let (ala_identity, ola_identity) = (new_identity(), new_identity());
    let (ala_id, ola_id) = (ala_identity.id(), ola_identity.id());
    let (ala_pq, ola_pq) = (pq_config(&ala_identity), pq_config(&ola_identity));

    let (ala, mut ala_events) = Node::spawn_with(
        &ala_identity,
        [ola_id],
        Network::LocalOnly,
        with_pq(&ala_pq),
    )
    .await
    .unwrap();
    let (ola, mut ola_events) = Node::spawn_with(
        &ola_identity,
        [ala_id],
        Network::LocalOnly,
        with_pq(&ola_pq),
    )
    .await
    .unwrap();

    ala.connect(loopback(&ola)).await.unwrap();
    assert!(matches!(next(&mut ala_events).await, Event::Connected { peer } if peer == ola_id));
    assert!(matches!(next(&mut ola_events).await, Event::Connected { peer } if peer == ala_id));

    // Each side now remembers the other's ML-DSA key, not yet verified.
    let ola_pin = ala_pq.pins.lock().unwrap().get(&ola_id).unwrap();
    assert_eq!(ola_pin.fingerprint, ola_pq.identity.fingerprint());
    assert!(!ola_pin.verified);
    let ala_pin = ola_pq.pins.lock().unwrap().get(&ala_id).unwrap();
    assert_eq!(ala_pin.fingerprint, ala_pq.identity.fingerprint());

    // Messages flow as before.
    let hello = Outgoing::new("Cześć!").unwrap();
    ala.send(ola_id, &hello).await.unwrap();
    assert!(matches!(
        next(&mut ola_events).await,
        Event::Message { peer, body, .. } if peer == ala_id && body == "Cześć!"
    ));

    // Both phones show the same safety number.
    let at_ala = pq::safety_number(
        &ala_id,
        &ala_pq.identity.fingerprint(),
        &ola_id,
        Some(&ola_pin.fingerprint),
    );
    let at_ola = pq::safety_number(
        &ola_id,
        &ola_pq.identity.fingerprint(),
        &ala_id,
        Some(&ala_pin.fingerprint),
    );
    assert_eq!(at_ala, at_ola);

    ala.shutdown().await;
    ola.shutdown().await;
}

#[tokio::test]
async fn a_different_key_is_refused() {
    let (ala_identity, ola_identity) = (new_identity(), new_identity());
    let (ala_id, ola_id) = (ala_identity.id(), ola_identity.id());
    let (ala_pq, ola_pq) = (pq_config(&ala_identity), pq_config(&ola_identity));

    // Ala remembers some other key for Ola, as if an impostor answered now.
    ala_pq
        .pins
        .lock()
        .unwrap()
        .check(&ola_id, &Fingerprint::of(b"the real Ola's key"))
        .unwrap();

    let (ala, mut ala_events) = Node::spawn_with(
        &ala_identity,
        [ola_id],
        Network::LocalOnly,
        with_pq(&ala_pq),
    )
    .await
    .unwrap();
    let (ola, _ola_events) = Node::spawn_with(
        &ola_identity,
        [ala_id],
        Network::LocalOnly,
        with_pq(&ola_pq),
    )
    .await
    .unwrap();

    assert!(ala.connect(loopback(&ola)).await.is_err());
    assert!(matches!(
        next(&mut ala_events).await,
        Event::SecurityAlert { peer, alert: Alert::PqKeyChanged } if peer == ola_id
    ));
    assert!(!ala.is_connected(&ola_id));
    // The remembered key stays as it was.
    assert_eq!(
        ala_pq
            .pins
            .lock()
            .unwrap()
            .get(&ola_id)
            .unwrap()
            .fingerprint,
        Fingerprint::of(b"the real Ola's key")
    );

    ala.shutdown().await;
    ola.shutdown().await;
}

#[tokio::test]
async fn older_versions_still_connect_until_a_key_was_proven() {
    let (ala_identity, ola_identity) = (new_identity(), new_identity());
    let (ala_id, ola_id) = (ala_identity.id(), ola_identity.id());
    let ala_pq = pq_config(&ala_identity);

    let (ala, mut ala_events) = Node::spawn_with(
        &ala_identity,
        [ola_id],
        Network::LocalOnly,
        with_pq(&ala_pq),
    )
    .await
    .unwrap();
    // Ola runs a version without post-quantum authentication.
    let (ola, mut ola_events) = Node::spawn(&ola_identity, [ala_id], Network::LocalOnly)
        .await
        .unwrap();

    ala.connect(loopback(&ola)).await.unwrap();
    assert!(matches!(next(&mut ala_events).await, Event::Connected { peer } if peer == ola_id));
    assert!(matches!(next(&mut ola_events).await, Event::Connected { peer } if peer == ala_id));
    assert!(!ala_pq.pins.lock().unwrap().is_pinned(&ola_id));
    let hello = Outgoing::new("Działa ze starszą wersją").unwrap();
    ala.send(ola_id, &hello).await.unwrap();
    assert!(matches!(next(&mut ola_events).await, Event::Message { .. }));
    ola.shutdown().await;
    ala.shutdown().await;
}

#[tokio::test]
async fn falling_back_to_the_old_protocol_is_refused_once_a_key_was_proven() {
    let (ala_identity, ola_identity) = (new_identity(), new_identity());
    let (ala_id, ola_id) = (ala_identity.id(), ola_identity.id());
    let ala_pq = pq_config(&ala_identity);
    let ola_key = PqIdentity::from_identity(&ola_identity)
        .unwrap()
        .fingerprint();
    ala_pq
        .pins
        .lock()
        .unwrap()
        .check(&ola_id, &ola_key)
        .unwrap();

    let (ala, mut ala_events) = Node::spawn_with(
        &ala_identity,
        [ola_id],
        Network::LocalOnly,
        with_pq(&ala_pq),
    )
    .await
    .unwrap();
    // Someone answers as Ola, but only with the old protocol.
    let (ola, _ola_events) = Node::spawn(&ola_identity, [ala_id], Network::LocalOnly)
        .await
        .unwrap();

    assert!(ala.connect(loopback(&ola)).await.is_err());
    assert!(matches!(
        next(&mut ala_events).await,
        Event::SecurityAlert { peer, alert: Alert::PqMissing } if peer == ola_id
    ));
    ala.shutdown().await;
    ola.shutdown().await;
}
