mod common;
use common::*;
use ed25519_dalek::SigningKey;
use phryktoria::node::{Config, Node};
use phryktoria::{
    alert::{self, *},
    keys::{key_id, Revocation, Role, SignatureError},
    node::NodeError,
    store::{Accepted, Store},
};
use proptest::prelude::*;

#[test]
fn genuine_alert_reaches_the_cell_and_fits_the_budget() {
    let a = alert(7, Kind::New, 0);
    let b = national(&a);
    assert!(b.len() <= 200, "{} bytes", b.len());
    let mut n = node(0);
    assert_eq!(n.accept_alert(&b, T).unwrap(), Accepted::New);
    let w = &n.on_air()[0];
    assert_eq!(w.message_identifier, 4370);
    assert!(w.el.ends_with("Προς παραλία"));
}

#[test]
fn forged_expired_and_replayed_alerts_are_refused() {
    let k = keys();
    let a = alert(7, Kind::New, 0);
    let bad = |b: &[u8], t| alert::verify(b, &ring(), t).unwrap_err();
    assert_eq!(bad(&alert::sign(&a, &[]).unwrap(), T), AlertError::Unsigned);
    assert_eq!(
        bad(&alert::sign(&a, &[&k.stranger]).unwrap(), T),
        AlertError::Signature(SignatureError::UnknownKey)
    );
    let good = national(&a);
    assert_eq!(bad(&good, T + 3600), AlertError::Expired);
    assert_eq!(bad(&good, T - 301), AlertError::FromFuture);
    let mut n = node(0);
    n.accept_alert(&good, T).unwrap();
    n.accept_alert(&national(&alert(8, Kind::Cancel, 7)), T)
        .unwrap();
    assert_eq!(n.accept_alert(&good, T + 1).unwrap(), Accepted::Duplicate);
    assert!(
        n.on_air().is_empty(),
        "a replay must not revive a cancelled alert"
    );
}

#[test]
fn field_alert_needs_two_people_not_two_keys() {
    let k = keys();
    let a = alert(7, Kind::New, 0);
    let check =
        |s: &[&ed25519_dalek::SigningKey]| alert::verify(&alert::sign(&a, s).unwrap(), &ring(), T);
    assert_eq!(check(&[&k.a]).unwrap_err(), AlertError::NeedsSecondOfficer);
    assert_eq!(
        check(&[&k.a, &k.a]).unwrap_err(),
        AlertError::NeedsSecondOfficer
    );
    assert_eq!(
        check(&[&k.a, &k.a2]).unwrap_err(),
        AlertError::NeedsSecondOfficer
    );
    assert_eq!(check(&[&k.a, &k.b]).unwrap().authority(), Authority::Field);
}

#[test]
fn field_team_cannot_cancel_a_national_alert() {
    let k = keys();
    let mut n = node(0);
    n.accept_alert(&national(&alert(7, Kind::New, 0)), T)
        .unwrap();
    let c = alert::sign(&alert(8, Kind::Cancel, 7), &[&k.a, &k.b]).unwrap();
    assert!(matches!(n.accept_alert(&c, T), Err(NodeError::NotAllowed)));
    // The same cancellation arriving first must not help it either.
    let mut m = node(0);
    m.accept_alert(&c, T).unwrap();
    m.accept_alert(&national(&alert(7, Kind::New, 0)), T)
        .unwrap();
    assert_eq!(n.on_air().len(), 1);
    assert_eq!(m.on_air().len(), 1);
}

#[test]
fn a_unit_or_the_centre_cannot_issue_alerts() {
    let a = alert(7, Kind::New, 0);
    for k in [&unit_key(1), &keys().centre] {
        let e = alert::verify(&alert::sign(&a, &[k]).unwrap(), &ring(), T).unwrap_err();
        assert_eq!(e, AlertError::Signature(SignatureError::WrongRole));
    }
}

#[test]
fn revoking_a_key_takes_its_alerts_off_air_and_survives_a_restart() {
    let k = keys();
    let mut ring = ring();
    let second = SigningKey::from_bytes(&[8; 32]);
    ring.trust(second.verifying_key(), Role::National, "GR-Alert backup");
    let file = tempfile::NamedTempFile::new().unwrap();
    let start = || {
        let id = phryktoria::node::Identity {
            key: unit_key(0),
            centre: (&k.open).into(),
        };
        Node::new(
            Config::default(),
            Store::open(file.path()).unwrap(),
            ring.clone(),
            id,
        )
        .unwrap()
    };
    let mut n = start();
    n.accept_alert(&national(&alert(7, Kind::New, 0)), T)
        .unwrap();
    let order = Revocation {
        target: key_id(&k.national.verifying_key()),
        issued: T,
    };
    assert!(
        n.accept_revocation(&order.sign(&k.a), T).is_err(),
        "an officer cannot revoke"
    );
    assert_eq!(n.on_air().len(), 1);
    n.accept_revocation(&order.sign(&second), T).unwrap();
    assert!(n.on_air().is_empty());
    drop(n);
    let mut n = start();
    n.tick(T + 1).unwrap();
    assert!(n.on_air().is_empty(), "still revoked after a restart");
    assert!(n
        .accept_alert(&national(&alert(9, Kind::New, 0)), T)
        .is_err());
}

#[test]
fn alert_expires_and_failed_cell_goes_quiet() {
    let mut n = node(0);
    n.accept_alert(&national(&alert(7, Kind::New, 0)), T)
        .unwrap();
    n.lte_ok = false;
    n.tick(T + 1).unwrap();
    assert!(n.on_air().is_empty());
    n.lte_ok = true;
    n.tick(T + 2).unwrap();
    assert_eq!(n.on_air().len(), 1);
    n.tick(T + 3600).unwrap();
    assert!(n.on_air().is_empty());
}

/// The live set must not depend on the order in which the mesh delivers alerts.
fn live_after(order: &[(u64, Kind, u64)]) -> Vec<u64> {
    let mut s = Store::in_memory().unwrap();
    for (id, kind, refs) in order {
        let v = alert::verify(&national(&alert(*id, *kind, *refs)), &ring(), T).unwrap();
        s.add_alert(&v, T).unwrap();
    }
    let mut ids: Vec<u64> = s
        .live_alerts(T)
        .unwrap()
        .iter()
        .map(|b| alert::verify(b, &ring(), T).unwrap().alert().id)
        .collect();
    ids.sort_unstable();
    ids
}

proptest! {
    #[test]
    fn arrival_order_does_not_matter(
        order in Just((1..=4).collect::<Vec<u64>>()).prop_shuffle(),
        target in prop_oneof![Just(None), (1u64..=3).prop_map(Some)],
    ) {
        // 1 is new, 2 updates 1, 3 updates 2, and 4 may cancel any of them.
        let msgs: Vec<_> = order.into_iter().filter_map(|i| match i {
            1 => Some((1, Kind::New, 0)),
            4 => target.map(|t| (4, Kind::Cancel, t)),
            i => Some((i, Kind::Update, i - 1)),
        }).collect();
        let want = if target.is_some() { vec![] } else { vec![3] };
        prop_assert_eq!(live_after(&msgs), want);
    }

    #[test]
    fn any_changed_bit_is_caught(byte in 0usize..150, bit in 0u8..8) {
        let mut b = national(&alert(7, Kind::New, 0));
        let i = byte % b.len();
        b[i] ^= 1 << bit;
        prop_assert!(alert::verify(&b, &ring(), T).is_err());
    }

    #[test]
    fn random_bytes_never_panic(b in proptest::collection::vec(any::<u8>(), 0..400)) {
        let _ = alert::verify(&b, &ring(), T);
        let _ = phryktoria::sos::Report::decode(&b);
        let _ = phryktoria::mesh::Frame::decode(&b);
        let _ = phryktoria::envelope::verify_carried(&b, &ring(), T);
        let _ = phryktoria::envelope::Receipt::verify(&b, &ring());
        let _ = Revocation::verify(&b, &ring());
    }
}
