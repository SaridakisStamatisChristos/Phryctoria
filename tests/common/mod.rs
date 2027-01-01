#![allow(dead_code)]
use ed25519_dalek::SigningKey;
use phryktoria::{
    alert::{self, *},
    centre::Centre,
    keys::{Keyring, Role},
    links::Link,
    node::{Config, Identity, Node},
    sos::*,
    store::Store,
    wire::Position,
    Time,
};
use x25519_dalek::{PublicKey, StaticSecret};

pub const T: Time = 1_800_000_000;
pub const ATHENS: Position = Position {
    lat_e6: 37_983_800,
    lon_e6: 23_727_500,
};

pub struct Keys {
    pub national: SigningKey,
    pub a: SigningKey,
    pub b: SigningKey,
    pub a2: SigningKey,
    pub stranger: SigningKey,
    pub centre: SigningKey,
    pub open: StaticSecret,
}
pub fn unit_key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[100 + n; 32])
}
pub fn keys() -> Keys {
    let k = |n| SigningKey::from_bytes(&[n; 32]);
    Keys {
        national: k(1),
        a: k(2),
        b: k(3),
        a2: k(4),
        stranger: k(5),
        centre: k(6),
        open: StaticSecret::from([7; 32]),
    }
}
pub fn ring() -> Keyring {
    let k = keys();
    let mut r = Keyring::default();
    r.trust(k.national.verifying_key(), Role::National, "GR-Alert");
    r.trust(k.a.verifying_key(), Role::Field, "Officer A");
    r.trust(k.a2.verifying_key(), Role::Field, "Officer A");
    r.trust(k.b.verifying_key(), Role::Field, "Officer B");
    r.trust(k.centre.verifying_key(), Role::Centre, "112");
    for n in 0..8 {
        r.trust(
            unit_key(n).verifying_key(),
            Role::Unit,
            &format!("Unit {n}"),
        );
    }
    r
}
pub fn alert(id: u64, kind: Kind, refs: u64) -> Alert {
    Alert {
        id,
        kind,
        refs,
        hazard: Hazard::Wildfire,
        severity: Severity::Extreme,
        centre: ATHENS,
        radius_m: 5000,
        starts: T,
        expires: T + 3600,
        code: 101,
        text: "Προς παραλία".into(),
    }
}
pub fn national(a: &Alert) -> Vec<u8> {
    alert::sign(a, &[&keys().national]).unwrap()
}
pub fn report(n: u8, need: Need) -> Report {
    Report {
        id: ReportId([n; 16]),
        need,
        source: Source::WifiPage,
        at: T,
        position: Some(Position {
            lat_e6: 38_000_000 + i32::from(n) * 10_000,
            ..ATHENS
        }),
        accuracy_m: 12,
        people: 2,
        injured: 0,
        battery: Some(41),
        text: "Βοήθεια στο υπόγειο".into(),
    }
}
pub fn centre() -> Centre {
    let k = keys();
    Centre::new(Store::in_memory().unwrap(), ring(), k.centre, k.open).unwrap()
}
pub fn node_with(n: u8, store: Store) -> Node {
    let id = Identity {
        key: unit_key(n),
        centre: PublicKey::from(&keys().open),
    };
    Node::new(Config::default(), store, ring(), id).unwrap()
}
pub fn node(n: u8) -> Node {
    node_with(n, Store::in_memory().unwrap())
}

/// Upload everything that is due, like the program's upload thread.
pub fn upload(n: &mut Node, c: &mut Centre, up: bool, now: Time) -> Vec<Vec<u8>> {
    let mut sent = Vec::new();
    while let Some(u) = n.next_upload(now).unwrap() {
        let reply = up.then(|| c.receive(&u.body, now).ok()).flatten();
        if !up {
            n.links.probe(u.links[0], false, now);
        }
        sent.push(u.body.clone());
        if !n.uploaded(&u, reply, now).unwrap() {
            break;
        }
    }
    sent
}
pub fn link(n: &mut Node, l: Link, up: bool, now: Time) {
    n.links.force(l, Some(up));
    n.tick(now).unwrap();
}
/// Order in which the centre received reports.
pub fn arrived(c: &Centre) -> Vec<u8> {
    let (_, r) = c.store().receipts_since(0, 1000).unwrap();
    r.iter()
        .map(|b| {
            let tag = phryktoria::envelope::Receipt::verify(b, &ring())
                .unwrap()
                .tag;
            (0..=255)
                .find(|n| phryktoria::envelope::Tag::of(ReportId([*n; 16])) == tag)
                .unwrap()
        })
        .collect()
}
