mod common;
use common::*;
use phryktoria::{
    envelope::*,
    links::{Link, LinkManager, Mode},
    sos::*,
    store::{Accepted, State, Store},
    Priority,
};
use proptest::prelude::*;

#[test]
fn danger_to_life_goes_first_and_nothing_is_lost_while_offline() {
    let (mut c, mut n) = (centre(), node(0));
    for (i, need) in [
        Need::Safe,
        Need::Water,
        Need::Trapped,
        Need::Other,
        Need::Medical,
    ]
    .into_iter()
    .enumerate()
    {
        n.accept_report(report(i as u8 + 1, need), i as u64, T)
            .unwrap();
    }
    for t in 0..600 {
        n.tick(T + t).unwrap();
        assert!(n.next_upload(T + t).unwrap().is_none());
    }
    link(&mut n, Link::SatelliteMessaging, true, T + 600);
    upload(&mut n, &mut c, true, T + 600);
    assert_eq!(arrived(&c), [3, 5, 2, 4, 1]);
    assert_eq!(n.store().queued().unwrap(), 0);
}

#[test]
fn failed_delivery_is_retried_until_112_accepts() {
    let (mut c, mut n) = (centre(), node(0));
    let id = ReportId([1; 16]);
    n.accept_report(report(1, Need::Medical), 1, T).unwrap();
    link(&mut n, Link::Terrestrial, true, T);
    for t in 0..40 {
        upload(&mut n, &mut c, false, T + t);
    }
    assert_eq!(
        n.store().report(id).unwrap().unwrap().state,
        State::Received
    );
    let mut tries = 0;
    for t in 40..80 {
        tries += upload(&mut n, &mut c, true, T + t).len();
    }
    assert_eq!(tries, 1);
    assert_eq!(
        n.store().report(id).unwrap().unwrap().state,
        State::Delivered
    );
}

#[test]
fn only_112_can_say_a_report_arrived() {
    let (mut c, mut n) = (centre(), node(0));
    let id = ReportId([1; 16]);
    n.accept_report(report(1, Need::Medical), 1, T).unwrap();
    link(&mut n, Link::Terrestrial, true, T);
    let u = n.next_upload(T).unwrap().unwrap();
    // A captured unit signs a receipt with its own, otherwise trusted, key.
    let fake = Receipt::sign(id, Outcome::Delivered, "", T, &unit_key(1));
    assert!(!n.uploaded(&u, Some(fake), T).unwrap());
    assert_eq!(
        n.store().report(id).unwrap().unwrap().state,
        State::Received
    );
    assert_eq!(n.store().queued().unwrap(), 1);
    let real = c.receive(&u.body, T).ok().unwrap();
    assert_eq!(
        c.receive(&u.body, T + 5).ok().unwrap(),
        real,
        "a repeat gets the same receipt"
    );
    assert!(n.accept_receipt(&real, T).unwrap());
    assert_eq!(n.store().queued().unwrap(), 0);
}

#[test]
fn an_answer_from_112_reaches_the_person_and_nobody_else_can_read_it() {
    let (mut c, mut n) = (centre(), node(0));
    let id = ReportId([1; 16]);
    n.accept_report(report(1, Need::Medical), 1, T).unwrap();
    link(&mut n, Link::Terrestrial, true, T);
    let sent = upload(&mut n, &mut c, true, T);
    assert_eq!(
        n.store().report(id).unwrap().unwrap().state,
        State::Delivered
    );
    assert!(c
        .answer(id, "Χειριστής 3", "Ασθενοφόρο καθ' οδόν", T + 5)
        .ok()
        .unwrap());
    assert!(
        !c.answer(id, "Άλλος", "", T + 6).ok().unwrap(),
        "the first answer stands"
    );
    let (_, news) = c.store().receipts_since(1, 10).unwrap();
    assert!(n.accept_receipt(&news[0], T + 7).unwrap());
    let r = n.store().report(id).unwrap().unwrap();
    assert_eq!(
        (r.state, r.note.as_deref()),
        (State::Answered, Some("Ασθενοφόρο καθ' οδόν"))
    );
    // Neither the report nor the answer shows on the air.
    for (hidden, clear) in [(&sent[0], "Βοήθεια"), (&news[0], "Ασθενοφόρο")] {
        assert!(!hidden.windows(clear.len()).any(|w| w == clear.as_bytes()));
        assert!(
            !hidden.windows(16).any(|w| w == id.0),
            "the id is a secret too"
        );
    }
}

#[test]
fn envelopes_open_only_at_the_centre_and_only_unchanged() {
    let k = keys();
    let e = Envelope::seal(&report(1, Need::Fire), &(&k.open).into());
    assert_eq!(e.open(&k.open).unwrap(), report(1, Need::Fire));
    assert!(e.open(&x25519_dalek::StaticSecret::from([8; 32])).is_err());
    for i in 0..e.bytes().len() {
        let mut b = e.bytes().to_vec();
        b[i] ^= 1;
        assert!(
            Envelope::parse(&b).map_or(true, |e| e.open(&k.open).is_err()),
            "byte {i}"
        );
    }
    let old = carry(&e, &unit_key(0), T);
    assert!(verify_carried(&old, &ring(), T + 601).is_err());
    assert!(
        verify_carried(&carry(&e, &k.a, T), &ring(), T).is_err(),
        "officers do not carry reports"
    );
}

#[test]
fn repeat_senders_rank_lower_but_are_kept() {
    let (mut c, mut n) = (centre(), node(0));
    for i in 1..=8 {
        n.accept_report(report(i, Need::Medical), 42, T).unwrap();
    }
    n.accept_report(report(9, Need::Medical), 7, T).unwrap();
    link(&mut n, Link::Terrestrial, true, T);
    upload(&mut n, &mut c, true, T);
    assert_eq!(arrived(&c), [1, 2, 3, 4, 5, 9, 6, 7, 8]);
}

#[test]
fn retry_of_the_same_report_is_harmless_and_neighbours_are_grouped() {
    let mut s = Store::in_memory().unwrap();
    let seal = |r: &Report| Envelope::seal(r, &(&keys().open).into());
    let a = report(1, Need::Trapped);
    assert_eq!(
        s.add_report(&a, Some(&seal(&a)), false, T).unwrap(),
        Accepted::New
    );
    assert_eq!(
        s.add_report(&a, Some(&seal(&a)), false, T).unwrap(),
        Accepted::Duplicate
    );
    let mut b = report(2, Need::Trapped);
    b.position = a.position;
    s.add_report(&b, Some(&seal(&b)), false, T + 60).unwrap();
    s.add_report(
        &report(3, Need::Trapped),
        Some(&seal(&report(3, Need::Trapped))),
        false,
        T + 60,
    )
    .unwrap();
    assert_eq!(s.report(b.id).unwrap().unwrap().group, Some(a.id));
    assert_eq!(s.report(ReportId([3; 16])).unwrap().unwrap().group, None);
    assert_eq!(s.queued().unwrap(), 3);
}

#[test]
fn purge_keeps_what_112_never_received() {
    let mut s = Store::in_memory().unwrap();
    let seal = |r: &Report| Envelope::seal(r, &(&keys().open).into());
    s.add_report(
        &report(1, Need::Medical),
        Some(&seal(&report(1, Need::Medical))),
        false,
        T,
    )
    .unwrap();
    s.add_report(
        &report(2, Need::Medical),
        Some(&seal(&report(2, Need::Medical))),
        false,
        T,
    )
    .unwrap();
    let raw = Receipt::sign(ReportId([1; 16]), Outcome::Delivered, "", T, &keys().centre);
    s.add_receipt(&Receipt::verify(&raw, &ring()).unwrap(), &raw, T)
        .unwrap();
    assert_eq!(s.purge_before(T + 1).unwrap(), 1);
    assert!(s.report(ReportId([2; 16])).unwrap().is_some());
}

#[test]
fn a_report_carries_every_working_link_best_first() {
    let mut n = node(0);
    n.accept_report(report(1, Need::Medical), 1, T).unwrap();
    link(&mut n, Link::Mesh, true, T);
    link(&mut n, Link::SatelliteBroadband, true, T);
    link(&mut n, Link::Cellular, true, T);
    let u = n.next_upload(T).unwrap().unwrap();
    assert_eq!(u.links, [Link::Cellular, Link::SatelliteBroadband]);
}

#[test]
fn links_settle_and_modes_do_not_bounce() {
    let mut l = LinkManager::default();
    for t in 0..15 {
        l.probe(Link::SatelliteBroadband, true, T + t);
        assert_eq!(l.best(), None);
    }
    l.probe(Link::SatelliteBroadband, true, T + 15);
    assert_eq!(l.best(), Some(Link::SatelliteBroadband));
    l.probe(Link::SatelliteBroadband, false, T + 16);
    l.probe(Link::SatelliteBroadband, false, T + 17);
    assert!(l.best().is_some());
    l.probe(Link::SatelliteBroadband, false, T + 18);
    assert_eq!(l.best(), None);

    // An operator's choice wins until the link is handed back.
    l.force(Link::Mesh, Some(true));
    l.probe(Link::Mesh, false, T);
    l.probe(Link::Mesh, false, T);
    l.probe(Link::Mesh, false, T);
    assert_eq!(l.best(), Some(Link::Mesh));
    l.force(Link::Mesh, None);
    assert_eq!(l.best(), None);

    let mut n = node(0);
    assert_eq!(n.mode(), Mode::Isolated);
    link(&mut n, Link::Terrestrial, true, T);
    assert_eq!(n.mode(), Mode::Connected);
    n.battery = 29;
    assert_eq!(n.mode(), Mode::LowPower);
    n.battery = 33;
    assert_eq!(n.mode(), Mode::LowPower);
    n.battery = 35;
    assert_eq!(n.mode(), Mode::Connected);
    n.lte_ok = false;
    assert_eq!(n.mode(), Mode::Relay);
}

prop_compose! {
    fn any_report()(id: [u8; 16], need in 1u8..=6, src in 1u8..=2, at in 1u64..T,
        pos in proptest::option::of((-90_000_000i32..=90_000_000, -180_000_000i32..=180_000_000)),
        accuracy_m: u16, people: u16, injured: u16, battery in proptest::option::of(any::<u8>()),
        text in "\\PC{0,120}") -> Report {
        Report { id: ReportId(id), need: need.try_into().unwrap(), source: src.try_into().unwrap(), at,
            position: pos.map(|(lat_e6, lon_e6)| phryktoria::wire::Position { lat_e6, lon_e6 }),
            accuracy_m, people, injured, battery, text }
    }
}
proptest! {
    #[test]
    fn reports_survive_the_radio_format(r in any_report()) {
        let r = r.normalise(T);
        prop_assert!(r.text.chars().count() <= MAX_TEXT_CHARS);
        prop_assert!(r.injured <= r.people);
        if r.injured > 0 { prop_assert_eq!(r.priority(), Priority::P1); }
        // Emoji take four bytes, so the radio format may shorten a rare text.
        let back = Report::decode(&r.encode()).unwrap();
        prop_assert_eq!(back, r);
    }
}
