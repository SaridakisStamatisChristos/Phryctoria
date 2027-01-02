//! The exact edge of every rule: the last value that passes and the first that
//! does not. Written after planting errors in the core and seeing which of them
//! no other test noticed.
mod common;
use common::*;
use ed25519_dalek::SigningKey;
use phryktoria::{
    alert::{self, *},
    broadcast::{CellBroadcast, MemoryCell, Warning},
    cap,
    envelope::{carry, hello, verify_carried, verify_hello, Envelope, EnvelopeError, Tag},
    keys::{key_id, lock_key, read_key, KeyEntry, Keyring, Revocation, Role},
    links::{Link, LinkManager, Mode, ModeMachine},
    mesh::{split, Airtime, Frame, Radio, Reassembler, Seen, HEADER},
    node::{Config, Identity, Node},
    sos::{Need, Report, ReportId},
    store::{Accepted, Store},
    wire::{clip, hex, unhex, Position, Reader, WireError},
    Priority, Time,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use x25519_dalek::PublicKey;

// ---- alerts ----

fn check(a: &Alert, now: Time) -> Result<(), AlertError> {
    alert::verify(&national(a), &ring(), now).map(drop)
}
fn changed(f: impl FnOnce(&mut Alert)) -> Alert {
    let mut a = alert(5, Kind::New, 0);
    f(&mut a);
    a
}

#[test]
fn an_alert_is_judged_exactly_at_its_limits() {
    let ok = |f: fn(&mut Alert)| check(&changed(f), T);
    assert_eq!(ok(|a| a.expires = a.starts + MAX_LIFETIME), Ok(()));
    assert_eq!(
        ok(|a| a.expires = a.starts + MAX_LIFETIME + 1),
        Err(AlertError::BadLifetime)
    );
    assert_eq!(ok(|a| a.expires = a.starts), Err(AlertError::BadLifetime));
    // The clocks of the issuer and the unit may differ a little.
    let early = changed(|_| ());
    assert_eq!(check(&early, T - CLOCK_SKEW), Ok(()));
    assert_eq!(
        check(&early, T - CLOCK_SKEW - 1),
        Err(AlertError::FromFuture)
    );
    assert_eq!(check(&early, early.expires - 1), Ok(()));
    assert_eq!(check(&early, early.expires), Err(AlertError::Expired));
    for (radius, good) in [(99, false), (100, true), (500_000, true), (500_001, false)] {
        let a = changed(|a| a.radius_m = radius);
        assert_eq!(check(&a, T).is_ok(), good, "{radius} m");
    }
    assert!(changed(|a| a.text = "x".repeat(MAX_TEXT)).encode().is_ok());
    assert!(changed(|a| a.text = "x".repeat(MAX_TEXT + 1))
        .encode()
        .is_err());
}

#[test]
fn only_updates_and_cancellations_name_an_earlier_alert() {
    for (id, kind, refs, good) in [
        (5, Kind::New, 0, true),
        (5, Kind::New, 4, false),
        (5, Kind::Update, 4, true),
        (5, Kind::Update, 0, false),
        (5, Kind::Update, 5, false),
        (5, Kind::Cancel, 4, true),
        (5, Kind::Cancel, 0, false),
        (0, Kind::New, 0, false),
        (0, Kind::Cancel, 4, false),
    ] {
        assert_eq!(check(&alert(id, kind, refs), T).is_ok(), good, "{kind:?}");
    }
}

#[test]
fn four_people_may_sign_but_not_five() {
    let k = keys();
    let mut r = ring();
    let fifth = SigningKey::from_bytes(&[9; 32]);
    r.trust(fifth.verifying_key(), Role::Field, "Officer C");
    let a = alert(5, Kind::New, 0);
    let four = [&k.national, &k.a, &k.b, &k.a2];
    let signed = alert::sign(&a, &four).unwrap();
    assert!(alert::verify(&signed, &r, T).is_ok());
    let five = [&k.national, &k.a, &k.b, &k.a2, &fifth];
    let refused = alert::sign(&a, &five).map(|s| alert::verify(&s, &r, T).is_err());
    assert!(refused.unwrap_or(true));
}

// ---- the cell ----

/// A cell that the test can look into while a unit owns it.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<(MemoryCell, usize)>>);
impl CellBroadcast for Shared {
    fn show(&mut self, w: Warning) {
        let mut c = self.0.lock().unwrap();
        c.1 += 1;
        c.0.show(w);
    }
    fn stop(&mut self, id: u64) {
        self.0.lock().unwrap().0.stop(id);
    }
}
impl Shared {
    fn ids(&self) -> Vec<u64> {
        let c = self.0.lock().unwrap();
        c.0 .0.iter().map(|w| w.alert_id).collect()
    }
}

#[test]
fn the_transmitter_shows_what_is_live_and_nothing_else() {
    let cell = Shared::default();
    let mut n = node(1).with_cell(Box::new(cell.clone()));
    for id in [5, 6] {
        n.accept_alert(&national(&alert(id, Kind::New, 0)), T)
            .unwrap();
    }
    let mut on = cell.ids();
    on.sort_unstable();
    assert_eq!(on, [5, 6]);
    for s in 1..5 {
        n.tick(T + s).unwrap();
    }
    assert_eq!(cell.0.lock().unwrap().1, 2, "each is handed over once");
    n.accept_alert(&national(&alert(7, Kind::Cancel, 5)), T + 5)
        .unwrap();
    assert_eq!(cell.ids(), [6]);
    assert_eq!(n.live_alerts(T + 5).unwrap().len(), 1);
    n.tick(T + 3600).unwrap();
    assert!(cell.ids().is_empty(), "expired");
}

#[test]
fn graver_alerts_repeat_more_often() {
    let repeat = |severity| {
        let signed = national(&changed(|a| a.severity = severity));
        let v = alert::verify(&signed, &ring(), T).unwrap();
        let w = Warning::new(&v, false);
        (w.message_identifier, w.repeat_every_s)
    };
    assert_eq!(repeat(Severity::Extreme), (4370, 10));
    assert_eq!(repeat(Severity::Severe), (4371, 30));
    assert_eq!(repeat(Severity::Advice), (4373, 60));
}

// ---- CAP ----

fn from_cap(head: &str, info: &str) -> Result<Alert, cap::CapError> {
    let xml = format!(
        "<alert><identifier>GR-1</identifier>{head}<info><expires>2027-01-15T14:00:00+02:00</expires>{info}</info></alert>"
    );
    cap::import(&xml, None, T)
}
const ACTUAL: &str = "<status>Actual</status><msgType>Alert</msgType>";
const AREA: &str = "<area><circle>38.0,23.7 2.5</circle></area>";

#[test]
fn every_kind_of_event_is_recognised_in_both_languages() {
    for (event, response, hazard, code) in [
        ("Wildfire", "Evacuate", Hazard::Wildfire, 101),
        ("Πυρκαγιά", "Shelter", Hazard::Wildfire, 102),
        ("Φωτιά", "", Hazard::Wildfire, 0),
        ("Earthquake", "", Hazard::Earthquake, 104),
        ("Σεισμός", "Shelter", Hazard::Earthquake, 104),
        ("Flash flood", "", Hazard::Flood, 103),
        ("Πλημμύρα", "Evacuate", Hazard::Flood, 103),
        ("Thunderstorm", "Shelter", Hazard::Storm, 102),
        ("Κακοκαιρία", "", Hazard::Storm, 0),
        ("Chemical spill", "Shelter", Hazard::Industrial, 102),
        ("Βιομηχανικό ατύχημα", "", Hazard::Industrial, 0),
        ("Missing person", "Evacuate", Hazard::Other, 0),
    ] {
        let info = format!(
            "<event>{event}</event><responseType>{response}</responseType><severity>Severe</severity>{AREA}"
        );
        let a = from_cap(ACTUAL, &info).unwrap();
        assert_eq!((a.hazard, a.code), (hazard, code), "{event} {response}");
        assert_eq!(a.severity, Severity::Severe);
    }
    let mild = from_cap(ACTUAL, &format!("<severity>Minor</severity>{AREA}")).unwrap();
    assert_eq!(mild.severity, Severity::Advice);
}

#[test]
fn updates_cancellations_and_odd_messages_keep_their_meaning() {
    let refs = "<references>s,GR-0,t</references>";
    let update = format!("<status>Actual</status><msgType>Update</msgType>{refs}");
    let a = from_cap(&update, AREA).unwrap();
    assert_eq!((a.kind, a.refs), (Kind::Update, cap::id_of("GR-0")));
    assert_ne!(cap::id_of("GR-0"), cap::id_of("GR-1"));
    let cancel = format!("<status>Actual</status><msgType>Cancel</msgType>{refs}");
    let a = from_cap(&cancel, &format!("<event>Flood</event>{AREA}")).unwrap();
    assert_eq!((a.kind, a.code), (Kind::Cancel, 199));
    let ack = format!("<status>Actual</status><msgType>Ack</msgType>{refs}");
    assert!(matches!(
        from_cap(&ack, AREA),
        Err(cap::CapError::Missing("msgType"))
    ));
    // Text in a CDATA block is text like any other.
    let info = format!("<instruction><![CDATA[Leave & don't return.]]></instruction>{AREA}");
    assert_eq!(
        from_cap(ACTUAL, &info).unwrap().text,
        "Leave & don't return."
    );
    // A document type is refused, even on a message that is otherwise good.
    let good = format!("<alert><identifier>G</identifier>{ACTUAL}<info><expires>2027-01-15T14:00:00+02:00</expires>{AREA}</info></alert>");
    assert!(cap::import(&good, None, T).is_ok());
    assert!(cap::import(&format!("<!DOCTYPE alert>{good}"), None, T).is_err());
}

#[test]
fn circles_and_polygons_are_covered_whole() {
    let a = from_cap(ACTUAL, AREA).unwrap();
    assert_eq!(a.radius_m, 2500);
    assert_eq!(a.centre, Position::from_degrees(38.0, 23.7).unwrap());
    // Two circles: the far edge of each must lie inside.
    let two = "<area><circle>38.0,23.7 2</circle><circle>38.1,23.7 3</circle></area>";
    let a = from_cap(ACTUAL, two).unwrap();
    for (lat, r) in [(38.0, 2000.0), (38.1, 3000.0)] {
        let p = Position::from_degrees(lat, 23.7).unwrap();
        assert!(a.centre.distance_m(p) + r <= f64::from(a.radius_m));
    }
    assert!(a.radius_m < 9_000, "{}", a.radius_m);
    let spot = from_cap(ACTUAL, "<area><circle>38.0,23.7 0</circle></area>").unwrap();
    assert_eq!(spot.radius_m, 100, "never smaller than an alert may be");
    for bad in ["38.0,23.7 -1", "38.0,23.7 inf", "38.0,23.7 NaN", "95,23 1"] {
        let info = format!("<area><circle>{bad}</circle></area>");
        assert!(from_cap(ACTUAL, &info).is_err(), "{bad}");
    }
}

// ---- envelopes and keys ----

#[test]
fn a_carried_report_and_a_greeting_are_fresh_for_ten_minutes() {
    let (key, r) = (unit_key(1), ring());
    let centre = PublicKey::from(&keys().open);
    let e = Envelope::seal(&report(1, Need::Medical), &centre);
    let carried = carry(&e, &key, T);
    let greeting = hello(&key, T);
    for (now, good) in [
        (T - CLOCK_SKEW - 1, false),
        (T - CLOCK_SKEW, true),
        (T, true),
        (T + 600, true),
        (T + 601, false),
    ] {
        assert_eq!(verify_carried(&carried, &r, now).is_ok(), good, "{now}");
        assert_eq!(verify_hello(&greeting, &r, now).is_ok(), good, "{now}");
    }
    let me = key_id(&key.verifying_key());
    assert_eq!(verify_hello(&greeting, &r, T).unwrap(), me);
    assert_eq!(verify_hello(&node(1).hello(T), &r, T).unwrap(), me);
    // Officers and strangers are not units.
    for other in [keys().a, keys().stranger] {
        assert!(verify_hello(&hello(&other, T), &r, T).is_err());
    }
}

#[test]
fn an_envelope_must_be_whole_and_match_its_label() {
    let k = keys();
    let e = Envelope::seal(&report(1, Need::Medical), &PublicKey::from(&k.open));
    // 16 bytes of label, one of class, 32 of key and at least 16 of proof.
    assert!(Envelope::parse(&e.bytes()[..65]).is_ok());
    assert!(Envelope::parse(&e.bytes()[..64]).is_err());
    let mut moved = e.bytes().to_vec();
    moved[..16].copy_from_slice(&Tag::of(ReportId([2; 16])).0);
    let opened = Envelope::parse(&moved).unwrap().open(&k.open);
    assert!(matches!(opened, Err(EnvelopeError::CannotOpen)));
}

#[test]
fn key_files_open_only_with_their_passphrase() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("k");
    let key = [42u8; 32];
    let never = || -> std::io::Result<String> { panic!("asked without need") };
    let say = |s: &str| {
        let s = s.to_owned();
        move || Ok(s)
    };
    std::fs::write(&path, lock_key(&key, None).unwrap()).unwrap();
    assert_eq!(*read_key(&path, never).unwrap(), key);

    let locked = lock_key(&key, Some("σωστό")).unwrap();
    assert!(!locked.contains(&hex(&key)));
    assert_ne!(locked, lock_key(&key, Some("σωστό")).unwrap());
    std::fs::write(&path, &locked).unwrap();
    assert_eq!(*read_key(&path, say("σωστό")).unwrap(), key);
    assert!(read_key(&path, say("λάθος")).is_err());

    for broken in ["", "zz", "abcd", "phk1:", "phk1:zz", &locked[..5 + 80]] {
        std::fs::write(&path, broken).unwrap();
        assert!(read_key(&path, say("σωστό")).is_err(), "{broken}");
    }
    let mut flipped = locked.into_bytes();
    let last = flipped.last_mut().unwrap();
    *last = if *last == b'0' { b'1' } else { b'0' };
    std::fs::write(&path, flipped).unwrap();
    assert!(read_key(&path, say("σωστό")).is_err());
}

#[test]
fn a_keyring_file_is_read_whole_or_refused() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("keyring.json");
    let entry = |k: &SigningKey, role, holder: &str| KeyEntry {
        holder: holder.into(),
        role,
        public: hex(k.verifying_key().as_bytes()),
    };
    let k = keys();
    let mut list = vec![
        entry(&k.national, Role::National, "GR-Alert"),
        entry(&k.a, Role::Field, "Officer A"),
    ];
    let save = |list: &[KeyEntry]| {
        std::fs::write(&path, serde_json::to_string(list).unwrap()).unwrap();
        Keyring::load(&path)
    };
    let loaded = save(&list).unwrap();
    assert_eq!(loaded.list().count(), 2);
    let signed = national(&alert(5, Kind::New, 0));
    assert!(alert::verify(&signed, &loaded, T).is_ok());
    list.push(entry(&k.a, Role::Field, "Officer B"));
    assert!(save(&list).is_err(), "one key for two people");
    list[2].public = "00".into();
    assert!(save(&list).is_err());
}

#[test]
fn a_revocation_is_told_from_an_alert() {
    let k = keys();
    let r = Revocation {
        target: key_id(&k.a.verifying_key()),
        issued: T,
    };
    assert!(Revocation::is(&r.sign(&k.national)));
    assert!(!Revocation::is(&national(&alert(5, Kind::New, 0))));
}

// ---- links and modes ----

#[test]
fn a_measured_link_counts_as_a_probe_and_shows_its_figures() {
    let mut l = LinkManager::default();
    for s in 0..=LinkManager::SETTLE {
        l.measured(Link::SatelliteBroadband, Duration::from_millis(48), T + s);
    }
    l.describe(Link::Cellular, Some("5G, 72%".into()));
    assert_eq!(l.states().len(), Link::ALL.len());
    for s in l.states() {
        let starlink = s.link == Link::SatelliteBroadband;
        assert_eq!((s.up, s.rtt_ms), (starlink, starlink.then_some(48)));
        assert_eq!(s.detail.is_some(), s.link == Link::Cellular);
    }
}

#[test]
fn modes_follow_the_battery_and_the_link() {
    let mode = |battery, link| ModeMachine::default().step(battery, true, link);
    for (link, want) in [
        (Link::Terrestrial, Mode::Connected),
        (Link::Cellular, Mode::Connected),
        (Link::SatelliteBroadband, Mode::Connected),
        (Link::SatelliteMessaging, Mode::Isolated),
        (Link::Mesh, Mode::Isolated),
    ] {
        assert_eq!(mode(100, Some(link)), want);
    }
    assert_eq!(mode(100, None), Mode::Isolated);
    assert_eq!(mode(30, None), Mode::Isolated);
    assert_eq!(mode(29, None), Mode::LowPower);
    let mut m = ModeMachine::default();
    m.step(29, true, None);
    assert_eq!(m.step(34, true, None), Mode::LowPower);
    assert_eq!(m.step(35, true, None), Mode::Isolated);
    assert_eq!(m.step(100, false, None), Mode::Relay);
}

// ---- mesh ----

#[test]
fn only_sensible_frames_are_read() {
    let good = Frame {
        id: [1; 8],
        index: 15,
        total: 16,
        hops_left: 3,
        body: vec![1],
    };
    assert_eq!(Frame::decode(&good.encode()).unwrap().index, 15);
    let bad = |f: fn(&mut Frame)| {
        let mut x = good.clone();
        f(&mut x);
        Frame::decode(&x.encode()).is_err()
    };
    assert!(bad(|f| (f.index, f.total) = (0, 0)));
    assert!(bad(|f| f.total = 17));
    assert!(bad(|f| f.index = 16));
    assert!(bad(|f| f.body.clear()));
}

#[test]
fn a_message_fills_sixteen_frames_at_most() {
    let mtu = HEADER + 10;
    assert_eq!(split(&[7; 160], mtu, 3).unwrap().len(), 16);
    assert!(split(&[7; 161], mtu, 3).is_err());
    assert!(split(&[], mtu, 3).is_err());
    assert_eq!(split(&[7; 3], HEADER + 1, 3).unwrap().len(), 3);
    assert!(split(&[7; 3], HEADER, 3).is_err());
}

#[test]
fn half_a_message_is_forgotten_after_two_minutes() {
    let f = split(&[7; 20], HEADER + 10, 3).unwrap();
    let mut r = Reassembler::default();
    assert!(r.push(&f[0], T).is_none());
    assert_eq!(r.pending(), 1);
    assert!(r.push(&f[1], T + 119).is_some());
    assert_eq!(r.pending(), 0);
    r.push(&f[0], T);
    assert!(
        r.push(&f[1], T + 120).is_none(),
        "the first half is too old"
    );
}

#[test]
fn the_memory_of_seen_messages_has_a_size() {
    let mut s = Seen::new(2);
    assert!(s.insert(1) && s.insert(2));
    assert!(!s.insert(1), "seen before");
    assert!(s.contains(&1) && s.contains(&2) && !s.contains(&3));
    assert!(s.insert(3));
    assert!(!s.contains(&1), "the oldest left");
    assert!(s.contains(&2) && s.contains(&3));
}

#[test]
fn slow_radio_settings_take_their_real_time() {
    // By hand from the Semtech formula, for 20 bytes at 125 kHz.
    let ms = |spreading| {
        Radio {
            spreading,
            ..Radio::default()
        }
        .airtime_ms(20)
    };
    assert!((ms(7) - 56.576).abs() < 0.001, "{}", ms(7));
    // From SF11 the low data rate setting applies.
    assert!((ms(12) - 1318.912).abs() < 0.001, "{}", ms(12));
}

#[test]
fn airtime_is_spent_to_the_last_millisecond() {
    let mut a = Airtime::new(0.1); // 360 s an hour
    assert!(a.spend(288_000.0, Priority::P1, T));
    assert!(!a.spend(1.0, Priority::P1, T), "a fifth is for alerts");
    assert!((a.share_used(T) - 0.8).abs() < 1e-9);
    assert!(a.spend(72_000.0, Priority::P0, T));
    assert!(!a.spend(1.0, Priority::P0, T + 3599));
    assert!(a.spend(1.0, Priority::P0, T + 3600));
}

// ---- the unit ----

fn sos(i: u32, need: Need) -> Report {
    let mut r = report(1, need);
    r.id.0[..4].copy_from_slice(&i.to_be_bytes());
    r
}

#[test]
fn a_full_radio_queue_gives_way_to_alerts() {
    let mut n = node(1);
    link(&mut n, Link::Mesh, true, T);
    assert!(n.next_frame(T).is_none());
    // Many answers from 112 wait for the radio.
    let centre_key = keys().centre;
    for i in 0..600 {
        let r = sos(i, Need::Water);
        n.accept_report(r.clone(), u64::from(i), T).unwrap();
        let signed = phryktoria::envelope::Receipt::sign(
            r.id,
            phryktoria::envelope::Outcome::Delivered,
            "",
            T,
            &centre_key,
        );
        n.accept_receipt(&signed, T).unwrap();
    }
    let a = national(&alert(5, Kind::New, 0));
    n.accept_alert(&a, T).unwrap();
    let f = Frame::decode(&n.next_frame(T).unwrap()).unwrap();
    let msg = [&[1u8][..], &a].concat();
    assert_eq!(f.id, phryktoria::mesh::msg_id(&msg), "the alert goes first");
    n.clear_radio();
    assert!(n.next_frame(T).is_none());
}

#[test]
fn the_share_of_airtime_is_shown() {
    let mut n = node(1);
    assert!(n.airtime_share(T).abs() < 1e-12);
    n.accept_alert(&national(&alert(5, Kind::New, 0)), T)
        .unwrap();
    while n.next_frame(T).is_some() {}
    let share = n.airtime_share(T);
    assert!(share > 0.0 && share < 0.1, "{share}");
}

#[test]
fn ten_minutes_later_a_sender_starts_afresh() {
    let mut n = node(1);
    let mut file = |i, at| n.accept_report(sos(i, Need::Water), 1, at).unwrap();
    for i in 0..60 {
        assert_eq!(file(i, T), Accepted::New);
    }
    assert_eq!(file(60, T + 599), Accepted::Refused);
    assert_eq!(file(60, T + 600), Accepted::New);
}

#[test]
fn a_unit_that_heard_the_receipt_another_way_stops_sending() {
    let (mut n, mut c) = (node(1), centre());
    link(&mut n, Link::Cellular, true, T);
    n.accept_report(report(1, Need::Medical), 1, T).unwrap();
    let u = n.next_upload(T).unwrap().unwrap();
    let receipt = c.receive(&u.body, T).unwrap();
    assert!(n.accept_receipt(&receipt, T).unwrap());
    assert!(!n.accept_receipt(&receipt, T).unwrap(), "no news twice");
    assert!(n.uploaded(&u, None, T).unwrap(), "112 has it");
}

#[test]
fn a_clock_set_back_is_recorded() {
    let mut n = node(1);
    let clock = |n: &Node| {
        let log = n.store().audit(10).unwrap();
        log.iter().filter(|l| l.2.contains("clock")).count()
    };
    n.tick(T).unwrap();
    n.tick(T - CLOCK_SKEW).unwrap();
    assert_eq!(clock(&n), 0, "a small correction is ordinary");
    n.tick(T).unwrap();
    n.tick(T - CLOCK_SKEW - 1).unwrap();
    assert_eq!(clock(&n), 1);
    let log = n.store().audit(1).unwrap();
    assert!(log[0].2.contains("301 s"), "{}", log[0].2);
}

#[test]
fn what_waits_is_tried_again_when_a_link_returns() {
    let mut n = node(1);
    link(&mut n, Link::Cellular, true, T);
    n.accept_report(report(1, Need::Medical), 1, T).unwrap();
    for _ in 0..3 {
        let at = T + 100;
        if let Some(u) = n.next_upload(at).unwrap() {
            n.uploaded(&u, None, at).unwrap();
        }
    }
    assert!(n.next_upload(T + 100).unwrap().is_none(), "it waits");
    link(&mut n, Link::Cellular, false, T + 100);
    assert!(n.next_upload(T + 100).unwrap().is_none());
    link(&mut n, Link::SatelliteBroadband, true, T + 101);
    assert!(n.next_upload(T + 101).unwrap().is_some());
}

// ---- reports and bytes ----

#[test]
fn a_report_is_corrected_not_refused() {
    let mut r = report(1, Need::Medical);
    r.at = T + 1;
    r.people = 0;
    r.injured = 7;
    r.battery = Some(101);
    r.text = format!("  a\u{7}b{}", "ω".repeat(200));
    r.position = Some(Position {
        lat_e6: 90_000_001,
        lon_e6: 0,
    });
    let n = r.clone().normalise(T);
    assert_eq!((n.at, n.people, n.injured), (T, 1, 1));
    assert_eq!((n.battery, n.position), (None, None));
    assert!(n.text.starts_with("a b") && n.text.chars().count() <= 80);
    r.at = T - 50;
    r.battery = Some(100);
    r.position = Some(Position {
        lat_e6: -90_000_000,
        lon_e6: 180_000_000,
    });
    let n = r.clone().normalise(T);
    assert_eq!(
        (n.at, n.battery, n.position),
        (T - 50, r.battery, r.position)
    );
    assert_eq!(Report::decode(&n.encode()).unwrap(), n);
    r.position = Some(Position {
        lat_e6: 0,
        lon_e6: 180_000_001,
    });
    assert_eq!(r.normalise(T).position, None);
}

#[test]
fn danger_to_life_is_recognised() {
    let class = |need, people, injured| {
        let mut r = report(1, need);
        (r.people, r.injured) = (people, injured);
        r.priority()
    };
    for need in [Need::Medical, Need::Trapped, Need::Fire] {
        assert_eq!(class(need, 1, 0), Priority::P1);
    }
    assert_eq!(class(Need::Hazard, 1, 0), Priority::P2);
    assert_eq!(class(Need::Hazard, 2, 0), Priority::P1);
    assert_eq!(class(Need::Water, 5, 0), Priority::P2);
    assert_eq!(class(Need::Water, 5, 1), Priority::P1);
    assert_eq!(class(Need::Safe, 5, 0), Priority::P3);
}

#[test]
fn bytes_are_read_exactly() {
    let mut r = Reader::new(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(r.u64().unwrap(), 0x0102_0304_0506_0708);
    assert_eq!(r.rest(), 1);
    assert_eq!(r.u16(), Err(WireError::Truncated));
    assert_eq!(r.finish(), Err(WireError::Trailing));
    assert_eq!(Reader::new(&[3, b'a', b'b', b'c']).text(3).unwrap(), "abc");
    assert!(Reader::new(&[3, b'a', b'b', b'c']).text(2).is_err());
    assert_eq!(clip("αβγ", 5), "αβ");
    assert_eq!(clip("αβγ", 6), "αβγ");
    assert_eq!(unhex(&hex(&[0, 0x9f, 0xff])).unwrap(), [0, 0x9f, 0xff]);
    assert_eq!(unhex(" 0A \n").unwrap(), [10]);
    assert!(unhex("abc").is_none() && unhex("0g").is_none());
}

#[test]
fn places_have_limits_and_true_distances() {
    let p = |lat, lon| Position::from_degrees(lat, lon);
    assert!(p(90.0, 180.0).is_some() && p(-90.0, -180.0).is_some());
    for (lat, lon) in [
        (90.1, 0.0),
        (0.0, 180.1),
        (f64::NAN, 0.0),
        (0.0, f64::INFINITY),
    ] {
        assert!(p(lat, lon).is_none());
    }
    let read = |p: Position| {
        let mut b = Vec::new();
        p.write(&mut b);
        Position::read(&mut Reader::new(&b))
    };
    let edge = Position {
        lat_e6: 90_000_000,
        lon_e6: -180_000_000,
    };
    assert_eq!(read(edge), Ok(edge));
    for (lat, lon) in [(1, 0), (0, -1)] {
        let over = Position {
            lat_e6: edge.lat_e6 + lat,
            lon_e6: edge.lon_e6 + lon,
        };
        assert!(read(over).is_err());
    }
    // One degree on the sphere, along a meridian and along the 60th parallel.
    let degree = 111_194.9;
    let far = |a: Position, b: Position| a.distance_m(b);
    let (o, n) = (p(0.0, 10.0).unwrap(), p(1.0, 10.0).unwrap());
    assert!((far(o, n) - degree).abs() < 1.0);
    let (w, e) = (p(60.0, 20.0).unwrap(), p(60.0, 21.0).unwrap());
    assert!((far(w, e) - degree / 2.0).abs() < 3.0);
}

// ---- storage ----

#[test]
fn neighbours_are_the_same_incident_within_fifty_metres_and_fifteen_minutes() {
    let mut s = Store::in_memory().unwrap();
    let mut file = |i: u32, north_m: f64, east_m: f64, need, at| {
        let mut r = sos(i, need);
        let lon_m = 111_194.9 * ATHENS_COS;
        r.position = Some(Position {
            lat_e6: ATHENS.lat_e6 + (north_m / 0.111_194_9) as i32,
            lon_e6: ATHENS.lon_e6 + (east_m / lon_m * 1e6) as i32,
        });
        s.add_report(&r, None, false, at).unwrap();
        s.report(r.id).unwrap().unwrap().group.is_some()
    };
    assert!(!file(1, 0.0, 0.0, Need::Medical, T));
    for (i, (n, e)) in [(49.0, 0.0), (-49.0, 0.0), (0.0, 49.0), (0.0, -49.0)]
        .into_iter()
        .enumerate()
    {
        assert!(file(10 + i as u32, n, e, Need::Medical, T), "{n} {e}");
    }
    assert!(!file(20, 400.0, 0.0, Need::Medical, T));
    assert!(!file(21, 0.0, 400.0, Need::Medical, T));
    assert!(!file(22, 0.0, 0.0, Need::Water, T), "another need");
    assert!(!file(23, 400.0, 0.0, Need::Medical, T + 901), "long ago");
}
const ATHENS_COS: f64 = 0.788_2;

#[test]
fn urgent_reports_wait_thirty_seconds_at_most_and_others_five_minutes() {
    for (need, longest) in [(Need::Medical, 30), (Need::Water, 300)] {
        let mut s = Store::in_memory().unwrap();
        let r = report(1, need);
        let e = Envelope::seal(&r, &PublicKey::from(&keys().open));
        s.add_report(&r, Some(&e), false, T).unwrap();
        let (mut now, mut waits) = (T, Vec::new());
        for _ in 0..12 {
            let o = s.next_due(now).unwrap().expect("due");
            s.defer(&o, now).unwrap();
            let from = now;
            while s.next_due(now).unwrap().is_none() {
                now += 1;
            }
            waits.push(now - from);
        }
        assert_eq!(&waits[..3], [2, 4, 8]);
        assert_eq!(waits.iter().max(), Some(&longest));
    }
}

#[test]
fn counts_answers_and_settings_are_kept() {
    let mut s = Store::in_memory().unwrap();
    for i in 0..3 {
        s.add_report(&sos(i, Need::Medical), None, false, T)
            .unwrap();
    }
    s.add_report(&sos(3, Need::Water), None, false, T).unwrap();
    let id = sos(0, Need::Medical).id;
    assert!(s.answer(id, "A", "έρχεται βοήθεια", T + 1).unwrap());
    assert!(
        !s.answer(id, "B", "άλλο", T + 2).unwrap(),
        "the first stands"
    );
    let kept = s.report(id).unwrap().unwrap();
    assert_eq!(kept.answered_by.as_deref(), Some("A"));
    let mut totals = s.totals().unwrap();
    totals.sort_by_key(|t| t.2);
    assert_eq!(totals, [(Need::Water, 1, 1), (Need::Medical, 2, 3)]);
    assert_eq!(s.meta("news").unwrap(), 0);
    s.set_meta("news", 7).unwrap();
    s.set_meta("news", 9).unwrap();
    assert_eq!(s.meta("news").unwrap(), 9);
}

#[test]
fn news_from_112_comes_in_order_and_starts_again_after_a_new_database() {
    let (mut n, mut c) = (node(1), centre());
    link(&mut n, Link::Cellular, true, T);
    for i in 1..=5 {
        n.accept_report(report(i, Need::Medical), u64::from(i), T)
            .unwrap();
    }
    upload(&mut n, &mut c, true, T);
    let (at, first) = c.store().receipts_since(0, 2).unwrap();
    let (end, rest) = c.store().receipts_since(at, 100).unwrap();
    assert_eq!((first.len(), rest.len()), (2, 3));
    assert!(c.store().receipts_since(end, 100).unwrap().1.is_empty());
    // The centre was set up afresh: the unit's old position means nothing.
    assert_eq!(c.store().receipts_since(end + 50, 100).unwrap().1.len(), 5);
}

/// A report stays due until 112 confirms it, even if its queue entry is lost.
#[test]
fn a_report_without_a_queue_entry_is_queued_again() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("unit.db");
    let sql = |q: &str| {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute(q, []).unwrap();
    };
    for harm in ["DELETE FROM outbox", "UPDATE outbox SET envelope=x'00'"] {
        let _ = std::fs::remove_file(&path);
        let mut n = node_with(1, Store::open(&path).unwrap());
        n.links.force(Link::Terrestrial, Some(true));
        n.accept_report(report(1, Need::Trapped), 1, T).unwrap();
        sql(harm);
        assert!(n.next_upload(T).unwrap().is_none());
        n.tick(T).unwrap();
        let mut c = centre();
        upload(&mut n, &mut c, true, T);
        assert_eq!(arrived(&c), [1], "{harm}");
        assert_eq!(n.store().queued().unwrap(), 0);
        n.tick(T + 300).unwrap();
        assert!(n.next_upload(T + 300).unwrap().is_none(), "sent once");
        drop(n);
    }
}

/// Everything a damaged database can still give moves to the new one.
#[test]
fn readable_entries_survive_a_damaged_database() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("unit.db");
    let k = keys();
    let mut n = node_with(1, Store::open(&path).unwrap());
    let revoke = Revocation {
        target: key_id(&k.a.verifying_key()),
        issued: T,
    };
    n.accept_revocation(&revoke.sign(&k.national), T).unwrap();
    for i in 0..400 {
        let mut r = sos(i, Need::Water);
        r.text = "κείμενο".repeat(10);
        n.accept_report(r, u64::from(i), T).unwrap();
    }
    drop(n);
    let _ = std::fs::remove_file(d.path().join("unit.db-wal"));
    // A burst of bad sectors in the middle of the file.
    let mut raw = std::fs::read(&path).unwrap();
    let middle = raw.len() / 2;
    raw[middle..middle + 12_288].fill(0xA5);
    std::fs::write(&path, raw).unwrap();

    let (s, aside) = Store::open_or_set_aside(&path, T).unwrap();
    assert!(aside.is_some(), "the damage is noticed");
    let mut n = node_with(1, s);
    let saved = n.store().reports(1000).unwrap().len();
    assert!(saved > 200, "{saved} of 400 reports");
    let gone = |n: &Node| !n.ring().list().any(|(id, _)| id == revoke.target);
    assert!(gone(&n), "the revoked key stays out");
    n.tick(T).unwrap();
    assert!(n.store().queued().unwrap() >= saved, "each is sent again");
}

#[test]
fn a_unit_keeps_its_own_settings() {
    let id = Identity {
        key: unit_key(1),
        centre: PublicKey::from(&keys().open),
    };
    let cfg = Config {
        name: "Unit 7".into(),
        ..Config::default()
    };
    let n = Node::new(cfg, Store::in_memory().unwrap(), ring(), id).unwrap();
    assert_eq!(n.cfg.name, "Unit 7");
    assert!(n.ring().list().count() > 5);
}

#[test]
fn only_real_damage_replaces_a_database() {
    // A wrong path is not damage, and nothing may be moved because of it.
    let d = tempfile::tempdir().unwrap();
    let folder = d.path().join("unit.db");
    std::fs::create_dir(&folder).unwrap();
    assert!(Store::open_or_set_aside(&folder, T).is_err());
    assert!(folder.is_dir());
}

#[test]
fn a_carried_report_is_taken_over_once() {
    let mut s = Store::in_memory().unwrap();
    let e = Envelope::seal(&report(1, Need::Water), &PublicKey::from(&keys().open));
    assert_eq!(s.add_carried(&e, T).unwrap(), Accepted::New);
    assert_eq!(s.add_carried(&e, T).unwrap(), Accepted::Duplicate);
}

#[test]
fn a_report_that_leaves_out_the_number_of_people_means_one() {
    let id = "01".repeat(16);
    let r: Report = serde_json::from_str(&format!(r#"{{"id":"{id}","need":"water"}}"#)).unwrap();
    assert_eq!(r.people, 1);
}

#[test]
fn orders_and_receipts_count_once_and_only_where_they_belong() {
    let k = keys();
    let mut n = node(1);
    let revoke = Revocation {
        target: key_id(&k.a.verifying_key()),
        issued: T,
    }
    .sign(&k.national);
    assert_eq!(n.accept_revocation(&revoke, T).unwrap(), Accepted::New);
    assert_eq!(
        n.accept_revocation(&revoke, T).unwrap(),
        Accepted::Duplicate
    );
    // A receipt for a report that never came through here is not this unit's.
    let signed = phryktoria::envelope::Receipt::sign(
        ReportId([9; 16]),
        phryktoria::envelope::Outcome::Delivered,
        "",
        T,
        &k.centre,
    );
    assert!(!n.accept_receipt(&signed, T).unwrap());
    assert!(n
        .store()
        .receipt(Tag::of(ReportId([9; 16])))
        .unwrap()
        .is_none());
}

// ---- whatever arrives ----

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(3000))]

    /// Anything can come over the radio, the Wi-Fi or a file. It is refused, or
    /// read, but it never stops the program.
    #[test]
    fn no_input_from_outside_stops_the_unit(
        raw in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..300),
        kind in 0u8..8,
        cut in 0usize..300,
        at in 0usize..300,
        bit in 0u8..8,
    ) {
        let (k, r) = (keys(), ring());
        // Half of the time a genuine message, cut short or with one bit changed.
        let e = Envelope::seal(&report(1, Need::Medical), &PublicKey::from(&k.open));
        let genuine = match kind {
            0 => national(&alert(5, Kind::New, 0)),
            1 => carry(&e, &unit_key(1), T),
            2 => hello(&unit_key(1), T),
            3 => Revocation { target: [1; 4], issued: T }.sign(&k.national),
            4 => e.bytes().to_vec(),
            5 => report(1, Need::Medical).encode(),
            _ => raw.clone(),
        };
        let mut b = genuine;
        b.truncate(cut.max(1));
        if let Some(x) = b.get_mut(at) {
            *x ^= 1 << bit;
        }
        let _ = alert::verify(&b, &r, T);
        let _ = verify_carried(&b, &r, T);
        let _ = verify_hello(&b, &r, T);
        let _ = Revocation::verify(&b, &r);
        let _ = Report::decode(&b);
        let _ = Envelope::parse(&b).map(|e| e.open(&k.open).is_ok());
        let _ = phryktoria::envelope::Receipt::verify(&b, &r);
        let text = String::from_utf8_lossy(&b);
        let _ = cap::import(&text, None, T);
        let _ = cap::import(&format!("<alert><info>{text}</info></alert>"), None, T);
        let _ = ReportId::parse(&text);
        let _ = unhex(&text);
        let mut n = node(1);
        let _ = n.on_frame(&b, T);
        for tag in 0..6u8 {
            let msg = [&[tag][..], &b].concat();
            for f in split(&msg, 200, 5).unwrap_or_default() {
                let _ = n.on_frame(&f.encode(), T);
            }
        }
    }
}

#[test]
fn a_device_sets_its_link_unless_an_operator_has() {
    use phryktoria::links::{Link, LinkManager};
    let mut l = LinkManager::default();
    l.set(Link::VhfUhf, true);
    assert!(l.is_up(Link::VhfUhf) && !l.is_up(Link::Mesh));
    assert_eq!(l.best_direct(), None, "it reaches other units, not 112");
    l.force(Link::VhfUhf, Some(false));
    l.set(Link::VhfUhf, true);
    assert!(!l.is_up(Link::VhfUhf));
    l.force(Link::VhfUhf, None);
    l.set(Link::VhfUhf, true);
    assert!(l.is_up(Link::VhfUhf));
}
