//! Units in the field are not all updated on the same day. What version 0.11
//! signed, sealed or locked must open in every later version. `v0.11.json` was
//! written by that version; never make it again with a newer one.
mod common;
use common::*;
use phryktoria::{
    alert::{self, Kind},
    envelope::*,
    keys::{key_id, read_key, Revocation},
    sos::Need,
    wire::unhex,
};
use serde_json::Value;
use x25519_dalek::PublicKey;

fn old(name: &str) -> Vec<u8> {
    let v: Value = serde_json::from_str(include_str!("v0.11.json")).unwrap();
    unhex(v[name].as_str().unwrap()).unwrap()
}

#[test]
fn messages_of_version_0_11_are_understood() {
    let (k, r) = (keys(), ring());
    let sent = report(1, Need::Medical);

    let a = alert(5, Kind::New, 0);
    assert!(alert::verify(&old("alert"), &r, T).is_ok());
    assert_eq!(national(&a), old("alert"), "the same alert, byte for byte");

    let e = Envelope::parse(&old("report")).unwrap();
    assert_eq!(e.open(&k.open).unwrap(), sent);
    let (unit, carried) = verify_carried(&old("carried"), &r, T).unwrap();
    assert_eq!(unit, key_id(&unit_key(1).verifying_key()));
    assert_eq!(carried, e);
    assert_eq!(verify_hello(&old("hello"), &r, T).unwrap(), unit);

    let receipt = Receipt::verify(&old("receipt"), &r).unwrap();
    assert_eq!(receipt.outcome, Outcome::Delivered);
    assert_eq!(receipt.note(sent.id).as_deref(), Some("Έρχεται βοήθεια"));
    let revoked = Revocation::verify(&old("revocation"), &r).unwrap();
    assert_eq!(revoked.target, key_id(&k.a.verifying_key()));
    assert_eq!(hello(&unit_key(1), T), old("hello"));
    // What this version seals has the old form and length.
    let new = Envelope::seal(&sent, &PublicKey::from(&k.open));
    assert_eq!(new.bytes().len(), e.bytes().len());
}

#[test]
fn a_key_file_of_version_0_11_opens_with_its_passphrase() {
    let v: Value = serde_json::from_str(include_str!("v0.11.json")).unwrap();
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("k");
    std::fs::write(&path, v["locked_key"].as_str().unwrap()).unwrap();
    let pass = |p: &str| {
        let p = p.to_owned();
        move || Ok(p)
    };
    assert_eq!(*read_key(&path, pass("σωστό")).unwrap(), [42; 32]);
    assert!(read_key(&path, pass("λάθος")).is_err());
}
