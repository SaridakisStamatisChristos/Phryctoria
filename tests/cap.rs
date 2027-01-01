mod common;
use common::*;
use phryktoria::{
    alert::{self, *},
    cap::*,
};

fn cap(body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><alert xmlns="urn:oasis:names:tc:emergency:cap:1.2">
<identifier>GR-1</identifier><sender>civilprotection</sender><sent>2027-01-15T10:00:00+02:00</sent>{body}</alert>"#
    )
}
const INFO: &str = "<info><language>en</language><event>Wildfire</event><severity>Extreme</severity><expires>2027-01-15T14:00:00+02:00</expires><instruction>Leave.</instruction><area><circle>1,1 1</circle></area></info>
<info><language>el-GR</language><event>Δασική πυρκαγιά</event><responseType>Evacuate</responseType><severity>Extreme</severity><expires>2027-01-15T14:00:00+02:00</expires>
<instruction>Φύγετε τώρα &amp; μην επιστρέψετε.</instruction><area><areaDesc>Δοκιμή</areaDesc><polygon>38.0,23.7 38.1,23.7 38.1,23.9 38.0,23.9 38.0,23.7</polygon></area></info>";
const HEAD: &str = "<status>Actual</status><msgType>Alert</msgType><scope>Public</scope>";

#[test]
fn greek_alert_becomes_a_valid_compact_alert() {
    let a = import(&cap(&format!("{HEAD}{INFO}")), None, T).unwrap();
    assert_eq!(
        (a.kind, a.hazard, a.severity, a.code),
        (Kind::New, Hazard::Wildfire, Severity::Extreme, 101)
    );
    assert_eq!(a.text, "Φύγετε τώρα & μην επιστρέψετε.");
    assert_eq!(a.id, id_of("GR-1"));
    // Every corner of the polygon lies inside the circle.
    for (lat, lon) in [(38.0, 23.7), (38.1, 23.7), (38.1, 23.9), (38.0, 23.9)] {
        let p = phryktoria::wire::Position::from_degrees(lat, lon).unwrap();
        assert!(a.centre.distance_m(p) <= f64::from(a.radius_m));
    }
    alert::verify(&national(&a), &ring(), a.starts).unwrap();
}

#[test]
fn cancel_points_at_the_right_alert_and_drills_stay_drills() {
    let c = cap(&format!("<status>Actual</status><msgType>Cancel</msgType><scope>Public</scope><references>s,GR-0,t s,GR-9,t</references>{INFO}"));
    let a = import(&c, None, T).unwrap();
    assert_eq!((a.kind, a.refs), (Kind::Cancel, id_of("GR-9")));
    let t = import(
        &cap(&format!(
            "<status>Exercise</status><msgType>Alert</msgType><scope>Public</scope>{INFO}"
        )),
        None,
        T,
    )
    .unwrap();
    assert_eq!(t.kind, Kind::Test);
}

#[test]
fn unsuitable_messages_are_refused() {
    let bad = |b: &str| import(&cap(b), None, T).is_err();
    assert!(bad(&format!(
        "<status>Draft</status><msgType>Alert</msgType>{INFO}"
    )));
    assert!(bad(&format!(
        "<status>Actual</status><msgType>Alert</msgType><scope>Private</scope>{INFO}"
    )));
    assert!(
        bad(&format!(
            "<status>Actual</status><msgType>Update</msgType>{INFO}"
        )),
        "an update must name its alert"
    );
    assert!(bad(HEAD), "no area or expiry");
    let bomb = r#"<!DOCTYPE a [<!ENTITY x "yyyy">]><alert><status>&x;</status></alert>"#;
    assert!(import(bomb, None, T).is_err());
}

#[test]
fn long_text_is_never_cut_inside_a_sentence() {
    let long = "Μείνετε μέσα. ".to_owned() + &"Μην επιστρέψετε στα σπίτια σας ".repeat(10);
    let xml = |t: &str| {
        cap(&format!(
            "{HEAD}{}",
            INFO.replace("Φύγετε τώρα &amp; μην επιστρέψετε.", t)
        ))
    };
    assert_eq!(import(&xml(&long), None, T).unwrap().text, "Μείνετε μέσα.");
    let endless = "Μην επιστρέψετε ".repeat(20);
    assert!(matches!(
        import(&xml(&endless), None, T),
        Err(CapError::TooLong)
    ));
    assert_eq!(
        import(&xml(&endless), Some("Μην επιστρέψετε."), T)
            .unwrap()
            .text,
        "Μην επιστρέψετε."
    );
}
