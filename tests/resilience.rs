//! What goes wrong in the field: clocks that jump, damaged disks, crowds.
mod common;
use common::*;
use phryktoria::{
    links::Link,
    mesh::{Airtime, Frame},
    sos::Need,
    store::{Accepted, Store},
    Priority,
};

const YEAR: u64 = 365 * 86_400;

/// A unit starts with a dead clock battery and a date years ahead. A satellite
/// then corrects it. Nothing that waits may keep waiting for the wrong date.
#[test]
fn a_clock_set_back_delays_no_report() {
    let mut n = node(1);
    n.links.force(Link::Terrestrial, Some(true));
    n.accept_report(report(1, Need::Trapped), 1, T + YEAR)
        .unwrap();
    let u = n.next_upload(T + YEAR).unwrap().unwrap();
    assert!(!n.uploaded(&u, None, T + YEAR).unwrap()); // the link failed
    assert!(n.next_upload(T).unwrap().is_some());
}

#[test]
fn a_clock_set_back_stops_no_repeated_alert() {
    let mut n = node(1);
    n.tick(T + YEAR).unwrap();
    while n.next_frame(T + YEAR).is_some() {}
    let a = national(&alert(5, phryktoria::alert::Kind::New, 0));
    n.accept_alert(&a, T).unwrap();
    while n.next_frame(T).is_some() {}
    n.tick(T + 1).unwrap();
    assert!(n.next_frame(T + 1).is_some(), "the alert is not repeated");
}

#[test]
fn a_link_settles_and_a_legal_airtime_holds_across_a_clock_change() {
    let mut n = node(1);
    n.links.probe(Link::Cellular, true, T + YEAR);
    for s in 0..=20 {
        n.links.probe(Link::Cellular, true, T + s);
    }
    assert_eq!(n.links.best(), Some(Link::Cellular));

    let mut a = Airtime::new(0.01);
    while a.spend(1000.0, Priority::P0, T + YEAR) {}
    // Still within the hour, whatever the clock says.
    assert!(!a.spend(1000.0, Priority::P0, T));
    assert!(a.spend(1000.0, Priority::P0, T + 3601));
}

/// One unreadable entry must not hold up everyone behind it.
#[test]
fn a_damaged_entry_does_not_block_the_queue() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("unit.db");
    let mut n = node_with(1, Store::open(&path).unwrap());
    n.links.force(Link::Terrestrial, Some(true));
    n.accept_report(report(1, Need::Trapped), 1, T).unwrap();
    n.accept_report(report(2, Need::Trapped), 2, T).unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE outbox SET envelope=x'00' WHERE seq=1", [])
        .unwrap();
    let u = n.next_upload(T).unwrap();
    assert!(u.is_some(), "the second report goes out");
    assert_eq!(n.store().queued().unwrap(), 2, "and nothing is thrown away");
}

#[test]
fn a_damaged_database_is_set_aside_and_the_unit_starts() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("unit.db");
    std::fs::write(&path, vec![7u8; 20_000]).unwrap();
    assert!(Store::open(&path).is_err());
    let (s, aside) = Store::open_or_set_aside(&path, T).unwrap();
    assert_eq!(s.queued().unwrap(), 0);
    let aside = aside.expect("the damaged file is kept");
    assert_eq!(std::fs::read(aside).unwrap(), vec![7u8; 20_000]);
    // A sound one is left alone.
    drop(s);
    assert!(Store::open_or_set_aside(&path, T).unwrap().1.is_none());
}

/// One phone cannot fill the disk, and nobody else notices that it tries.
#[test]
fn a_flood_from_one_sender_is_stopped() {
    let mut n = node(1);
    let mut kept = 0;
    for i in 0..500u32 {
        let mut r = report(1, Need::Medical);
        r.id.0[..4].copy_from_slice(&i.to_be_bytes());
        r.id.0[5] = 9;
        if n.accept_report(r, 1, T).unwrap() == Accepted::New {
            kept += 1;
        }
    }
    assert_eq!(kept, 60);
    let other = n.accept_report(report(2, Need::Medical), 2, T).unwrap();
    assert_eq!(other, Accepted::New);
    // Filed before, so the phone may still ask again.
    let mut again = report(1, Need::Medical);
    again.id.0[..4].copy_from_slice(&0u32.to_be_bytes());
    again.id.0[5] = 9;
    assert_eq!(n.accept_report(again, 1, T).unwrap(), Accepted::Duplicate);
}

/// The hop count is not signed, so a stranger could raise it.
#[test]
fn a_raised_hop_count_is_cut_to_the_units_own() {
    let mut n = node(1);
    let signed = national(&alert(5, phryktoria::alert::Kind::New, 0));
    let msg = [&[1u8][..], &signed].concat();
    for mut f in phryktoria::mesh::split(&msg, 200, 5).unwrap() {
        f.hops_left = 255;
        n.on_frame(&f.encode(), T).unwrap();
    }
    let sent = Frame::decode(&n.next_frame(T).unwrap()).unwrap();
    assert!(sent.hops_left < 5, "{}", sent.hops_left);
}
