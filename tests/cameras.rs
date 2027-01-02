//! What cameras see, from the picture to the report at 112.

mod common;
use common::*;
use phryktoria::{
    camera::{
        heat::{self, Settings},
        place::{bearing, Fix},
        Persistence, Plane,
    },
    links::Link,
    node::Node,
    sensors::{Detection, Sensors, Sighting, View},
    wire::Position,
};

const KM: f64 = 1.0 / 111.32;
fn pos(north_km: f64, east_km: f64) -> Position {
    let lat = 38.0 + north_km * KM;
    Position::from_degrees(lat, 23.9 + east_km * KM / 38f64.to_radians().cos()).unwrap()
}
fn view(camera: &str, from: Position, to: Position, within: Option<f64>) -> View {
    View {
        camera: camera.into(),
        name: format!("Κάμερα {camera}"),
        from,
        bearing: bearing(from, to),
        fix: within.map(|within_m| Fix { at: to, within_m }),
    }
}
const FIRE: (f64, f64) = (5.0, 3.0);
fn fire() -> Position {
    pos(FIRE.0, FIRE.1)
}
fn ground_sensor(at: Position) -> Sensors {
    let (lat, lon) = (f64::from(at.lat_e6) / 1e6, f64::from(at.lon_e6) / 1e6);
    Sensors::load(&format!(
        r#"[{{"id":"a840410000000001","name":"Δάσος","hazard":"wildfire","at":[{lat},{lon}],
            "rules":[{{"field":"co","test":"above","watch":3,"warning":8,"readings":1}}]}}]"#
    ))
    .unwrap()
}
fn smell(s: &mut Sensors, t: u64) -> Option<Detection> {
    let body = serde_json::json!({ "id": "a840410000000001", "values": { "co": 20 } });
    let r = phryktoria::sensors::Reading::parse(None, &body)
        .unwrap()
        .unwrap();
    s.feed(&r, t)
}

#[test]
fn one_camera_suggests_and_a_second_confirms_and_places() {
    let (a, b) = (pos(0.0, 0.0), pos(1.0, 9.0));
    let mut s = Sensors::default();
    let d = s.see(view("a", a, fire(), None), T).unwrap();
    assert!(!d.confirmed);
    assert_eq!(d.place(), None, "one direction is no place");
    assert_eq!(d.line(), "Φωτιά 31°: Κάμερα a");
    // The same camera again adds nothing, however often.
    for t in 1..50 {
        assert!(s.see(view("a", a, fire(), None), T + 30 * t).is_none());
    }
    let d2 = s.see(view("b", b, fire(), None), T + 1500).unwrap();
    assert!(d2.id == d.id && d2.confirmed);
    assert!(d2.place().unwrap().distance_m(fire()) < 50.0);
    assert_eq!(
        d2.sighting.unwrap().seen,
        T,
        "it burns since it was first seen"
    );
}

#[test]
fn another_fire_is_another_detection() {
    let a = pos(0.0, 0.0);
    let mut s = Sensors::default();
    let one = s.see(view("a", a, fire(), Some(200.0)), T).unwrap();
    let two = s.see(view("a", a, pos(5.0, -4.0), Some(200.0)), T).unwrap();
    // Another camera sees something far from both.
    let three = s
        .see(view("b", pos(1.0, 9.0), pos(12.0, 9.0), Some(200.0)), T)
        .unwrap();
    assert!(one.id != two.id && two.id != three.id);
    assert!(!three.confirmed);
}

#[test]
fn cameras_people_and_ground_sensors_confirm_each_other() {
    let a = pos(0.0, 0.0);
    let told = |t| Sighting {
        at: fire(),
        seen: t,
        within_m: 300.0,
    };
    // First the camera, then a call, with and without a map.
    for within in [None, Some(900.0)] {
        let mut s = Sensors::default();
        let d = s.see(view("a", a, fire(), within), T).unwrap();
        let e = s.report_fire(told(T + 300), T + 300);
        assert!(e.id == d.id && e.confirmed, "{within:?}");
        assert_eq!(e.place(), Some(fire()));
        // The first call counts once; a second one is a fire that moved.
        assert_ne!(s.report_fire(told(T + 600), T + 600).id, d.id);
    }
    // First the call, then the camera: the caller's place stays.
    let mut s = Sensors::default();
    let d = s.report_fire(told(T), T);
    let e = s
        .see(view("a", a, pos(5.2, 3.1), Some(50.0)), T + 60)
        .unwrap();
    assert!(e.id == d.id && e.confirmed);
    assert_eq!(e.place(), Some(fire()));
    // A ground sensor before and after the camera.
    let mut s = ground_sensor(pos(5.3, 3.4));
    let d = smell(&mut s, T).unwrap();
    let e = s.see(view("a", a, fire(), Some(200.0)), T + 60).unwrap();
    assert!(e.id == d.id && e.confirmed);
    for within in [None, Some(200.0)] {
        let mut s = ground_sensor(pos(5.3, 3.3));
        let d = s.see(view("a", a, fire(), within), T).unwrap();
        let e = smell(&mut s, T + 60).unwrap();
        assert!(e.id == d.id && e.confirmed, "{within:?}");
    }
}

#[test]
fn a_false_alarm_that_was_closed_stays_quiet_for_an_hour() {
    let a = pos(0.0, 0.0);
    let mut s = Sensors::default();
    let d = s.see(view("a", a, fire(), None), T).unwrap();
    assert!(s.close(d.id, T + 60));
    assert!(s.see(view("a", a, fire(), None), T + 90).is_none());
    assert!(s.detections().is_empty());
    // Another direction, or another camera, is still believed.
    assert!(s.see(view("a", a, pos(5.0, -4.0), None), T + 90).is_some());
    assert!(s
        .see(view("b", pos(1.0, 9.0), fire(), None), T + 90)
        .is_some());
    assert!(s.see(view("a", a, fire(), None), T + 60 + 3600).is_some());
}

#[test]
fn a_fire_stays_open_when_the_camera_goes_blind() {
    let mut s = Sensors::default();
    s.see(view("a", pos(0.0, 0.0), fire(), None), T).unwrap();
    let open = |s: &mut Sensors, t| s.view(t)["detections"].as_array().unwrap().len();
    assert_eq!(open(&mut s, T + 12 * 3600 - 1), 1);
    assert_eq!(open(&mut s, T + 12 * 3600), 0);
}

#[test]
fn heat_in_a_picture_reaches_112_but_never_the_air() {
    let set: Settings = serde_json::from_str(r#"{"scale": [-20, 550]}"#).unwrap();
    let mut n: Node = node(0);
    link(&mut n, Link::SatelliteBroadband, true, T);
    let (mut c, mut lasting) = (centre(), Persistence::default());
    let mut seen = 0;
    for i in 0..6u64 {
        let mut p = Plane::new(64, 48, vec![0.08; 64 * 48]).unwrap();
        if i >= 2 {
            for x in 30..33 {
                p.cells[20 * 64 + x] = 0.7;
            }
        }
        for _ in lasting.next(&heat::find(&set.degrees(p), &set), &[]) {
            let v = view("a", pos(0.0, 0.0), fire(), Some(100.0));
            if let Some(d) = n.see(v, T + 30 * i).unwrap() {
                n.keep_picture(d.id, vec![1, 2, 3]);
                assert_eq!(n.picture(d.id), Some(&[1u8, 2, 3][..]));
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 1);
    upload(&mut n, &mut c, true, T + 200);
    assert_eq!(c.store().receipts_since(0, 10).unwrap().1.len(), 1);
    assert!(n.on_air().is_empty());
}
