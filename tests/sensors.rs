//! Sensors: false alarms stay quiet, real events reach the operator and 112, and
//! nothing reaches the public without people's signatures.

mod common;
use common::*;
use phryktoria::{
    alert::Hazard,
    links::Link,
    node::Node,
    sensors::{Detection, Reading, Sensors, Sighting},
    sos::{Need, Source},
    wire::Position,
    Priority, Time,
};
use serde_json::{json, Value};

const LIST: &str = include_str!("../deploy/sensors.example.json");
const FIRE_A: &str = "a840410000000001";
const FIRE_B: &str = "a840410000000002";
const RIVER: &str = "a840410000000011";
const QUAKE_A: &str = "a840410000000021";
const QUAKE_B: &str = "a840410000000022";

fn unit() -> Node {
    let mut n = node(0);
    n.sensors = Sensors::load(LIST).unwrap();
    n
}
fn feed(n: &mut Node, id: &str, values: Value, now: Time) -> Option<Detection> {
    let r = Reading::parse(None, &json!({ "id": id, "values": values }))
        .unwrap()
        .unwrap();
    n.feed_sensor(&r, now).unwrap()
}
fn smoke(n: &mut Node, id: &str, ppm: f64, now: Time) -> Option<Detection> {
    feed(n, id, json!({ "co": ppm }), now)
}

#[test]
fn one_bad_reading_raises_nothing() {
    let mut n = unit();
    for (i, ppm) in [2.0, 9.9, 2.0, 3.0, 9.9, 2.0].into_iter().enumerate() {
        assert!(smoke(&mut n, FIRE_A, ppm, T + 60 * i as Time).is_none());
    }
    assert!(n.store().reports(10).unwrap().is_empty());
}

#[test]
fn a_second_sensor_confirms_and_the_report_moves_up() {
    let mut n = unit();
    smoke(&mut n, FIRE_A, 8.6, T);
    let one = smoke(&mut n, FIRE_A, 9.1, T + 60).unwrap();
    assert!(!one.confirmed && one.hazard == Hazard::Wildfire);
    // The same sensor repeating itself is not a second opinion.
    for i in 2..20 {
        assert!(smoke(&mut n, FIRE_A, 9.4, T + 60 * i).is_none());
    }
    smoke(&mut n, FIRE_B, 8.3, T + 1200);
    let two = smoke(&mut n, FIRE_B, 8.8, T + 1260).unwrap();
    assert!(two.confirmed && two.id == one.id && two.sensors.len() == 2);

    let list = n.store().reports(10).unwrap();
    let classes: Vec<_> = list
        .iter()
        .map(|r| (r.report.need, r.report.source, r.priority))
        .collect();
    assert_eq!(
        classes,
        [
            (Need::Hazard, Source::Sensor, Priority::P1),
            (Need::Hazard, Source::Sensor, Priority::P2)
        ]
    );
    // A detection is only a suggestion. Nothing goes on air.
    n.tick(T + 1260).unwrap();
    assert!(n.on_air().is_empty() && n.live_alerts(T + 1260).unwrap().is_empty());
}

#[test]
fn a_detection_crosses_the_links_to_112() {
    let (mut n, mut c) = (unit(), centre());
    smoke(&mut n, FIRE_A, 8.6, T);
    smoke(&mut n, FIRE_A, 9.1, T + 60);
    link(&mut n, Link::SatelliteBroadband, true, T + 60);
    upload(&mut n, &mut c, true, T + 60);
    let at_112 = &c.store().reports(10).unwrap()[0];
    assert_eq!(at_112.report.need, Need::Hazard);
    assert!(
        at_112.report.text.starts_with("Φωτιά: "),
        "{}",
        at_112.report.text
    );
}

#[test]
fn a_river_warns_by_level_and_by_speed() {
    // The radar measures down to the water, so a flood makes the number smaller.
    let mut n = unit();
    let mut first = None;
    for i in 0..12 {
        let metres = 4.0 - 0.12 * i as f64; // 0.72 m an hour, still far from the bank
        first = first
            .or(feed(&mut n, RIVER, json!({ "distance": metres }), T + 600 * i).map(|d| (i, d)));
    }
    let (i, d) = first.expect("a fast rise is a warning");
    assert!(i <= 3 && d.hazard == Hazard::Flood, "{i}");

    let mut n = unit();
    feed(&mut n, RIVER, json!({ "distance": 0.9 }), T);
    assert!(feed(&mut n, RIVER, json!({ "distance": 0.9 }), T + 600).is_some());
}

#[test]
fn shaking_needs_two_places_within_minutes() {
    let mut n = unit();
    assert!(
        !feed(&mut n, QUAKE_A, json!({ "pga": 0.21 }), T)
            .unwrap()
            .confirmed
    ); // a lorry, perhaps
    feed(&mut n, QUAKE_A, json!({ "pga": 0.0 }), T + 60);
    feed(&mut n, QUAKE_A, json!({ "pga": 0.0 }), T + 120);
    // Ten minutes later the other one jolts: that is not the same shaking.
    assert!(feed(&mut n, QUAKE_B, json!({ "pga": 0.2 }), T + 720).is_none());

    // Both together, later, are.
    feed(&mut n, QUAKE_A, json!({ "pga": 0.3 }), T + 1300);
    let both = feed(&mut n, QUAKE_B, json!({ "pga": 0.3 }), T + 1310);
    assert!(both.unwrap().confirmed);

    let mut n = unit();
    feed(&mut n, QUAKE_A, json!({ "pga": 0.21 }), T);
    assert!(
        feed(&mut n, QUAKE_B, json!({ "pga": 0.18 }), T + 8)
            .unwrap()
            .confirmed
    );
}

#[test]
fn silence_and_old_news_are_noticed() {
    let mut n = unit();
    smoke(&mut n, FIRE_A, 2.0, T);
    let silent = |n: &mut Node, t| {
        let v = n.sensors.view(t);
        v["list"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == FIRE_A)
            .unwrap()["silent"]
            == true
    };
    assert!(!silent(&mut n, T + 600) && silent(&mut n, T + 7200));
    // Stored readings that arrive late describe the past.
    for t in [T - 7200, T - 7100] {
        let r = Reading::parse(
            None,
            &json!({ "id": FIRE_A, "time": t, "values": { "co": 9.5 } }),
        )
        .unwrap()
        .unwrap();
        assert!(n.feed_sensor(&r, T).unwrap().is_none());
    }
    // A device nobody listed changes nothing but a counter.
    assert!(smoke(&mut n, "ffffffffffffffff", 9.9, T).is_none());
    assert_eq!(n.sensors.unknown, 1);
}

#[test]
fn alarms_clear_and_a_new_event_is_a_new_detection() {
    let mut n = unit();
    smoke(&mut n, FIRE_A, 8.6, T);
    let first = smoke(&mut n, FIRE_A, 8.6, T + 60).unwrap();
    for i in 2..60 {
        assert!(smoke(&mut n, FIRE_A, 1.0, T + 60 * i).is_none());
    }
    assert_eq!(n.sensors.view(T + 3600)["detections"], json!([]));
    smoke(&mut n, FIRE_A, 8.6, T + 7200);
    assert_ne!(smoke(&mut n, FIRE_A, 8.6, T + 7260).unwrap().id, first.id);
}

#[test]
fn a_real_lorawan_server_message_is_understood() {
    // Written by ChirpStack's own message library (4.20), not typed by hand.
    let cs: Value = serde_json::from_str(include_str!("chirpstack.json")).unwrap();
    let r = Reading::parse(Some("up"), &cs["up"]).unwrap().unwrap();
    assert_eq!(
        (r.id.as_str(), r.battery, r.at),
        (FIRE_A, Some(88), Some(1_800_000_000))
    );
    let mut n = unit();
    n.feed_sensor(&r, T).unwrap();
    assert!(n.feed_sensor(&r, T + 60).unwrap().is_some());
    let s = Reading::parse(Some("status"), &cs["status"])
        .unwrap()
        .unwrap();
    assert_eq!(s.battery, Some(64));
    assert!(Reading::parse(Some("join"), &cs["up"]).unwrap().is_none());
}

#[test]
fn a_wrong_sensor_list_is_refused_with_a_reason() {
    let bad = |from: &str, to: &str| {
        Sensors::load(&LIST.replacen(from, to, 1))
            .err()
            .unwrap()
            .to_string()
    };
    assert!(bad(FIRE_A, "12").contains("16 hex"));
    assert!(bad(FIRE_B, FIRE_A).contains("twice"));
    assert!(bad("\"warning\": 8", "\"warning\": 1").contains("worse"));
    assert!(bad("\"field\": \"co\"", "\"feild\": \"co\"").contains("feild"));
}

// ---- the exact edges ----

/// One sensor at a place, with one rule and no wish for a second reading.
fn lone(hazard: &str, test: &str, watch: f64, warning: f64, more: Value) -> Sensors {
    let mut s = json!({ "id": FIRE_A, "name": "A", "hazard": hazard, "at": [39.0, 22.0],
        "rules": [{ "field": "v", "test": test, "watch": watch, "warning": warning, "readings": 1 }] });
    for (k, v) in more.as_object().unwrap() {
        s[k] = v.clone();
    }
    Sensors::load(&json!([s]).to_string()).unwrap()
}
fn read(v: f64) -> Reading {
    Reading::parse(None, &json!({ "id": FIRE_A, "values": { "v": v } }))
        .unwrap()
        .unwrap()
}
fn level(s: &mut Sensors, now: Time) -> String {
    s.view(now)["list"][0]["level"].as_str().unwrap().into()
}

#[test]
fn a_limit_counts_from_its_own_value() {
    for (v, want) in [
        (2.9, "normal"),
        (3.0, "watch"),
        (7.9, "watch"),
        (8.0, "warning"),
    ] {
        let mut s = lone("wildfire", "above", 3.0, 8.0, json!({}));
        assert_eq!(s.feed(&read(v), T).is_some(), want == "warning", "{v}");
        assert_eq!(level(&mut s, T), want, "{v}");
    }
    for (v, want) in [
        (1.9, "normal"),
        (1.8, "watch"),
        (1.1, "watch"),
        (1.0, "warning"),
    ] {
        let mut s = lone("flood", "below", 1.8, 1.0, json!({}));
        s.feed(&read(v), T);
        assert_eq!(level(&mut s, T), want, "{v}");
    }
}

#[test]
fn a_speed_is_measured_over_ten_minutes_to_an_hour() {
    for (test, sign) in [("rise_per_hour", 1.0), ("fall_per_hour", -1.0)] {
        let mut s = lone("flood", test, 0.3, 0.6, json!({}));
        s.feed(&read(5.0), T);
        s.feed(&read(5.0 + 4.0 * sign), T + 599);
        assert_eq!(level(&mut s, T + 599), "normal", "too soon to tell");
        let mut s = lone("flood", test, 0.3, 0.6, json!({}));
        s.feed(&read(5.0), T);
        s.feed(&read(5.0 + 0.11 * sign), T + 600);
        assert_eq!(level(&mut s, T + 600), "warning", "0.66 an hour");
        let mut s = lone("flood", test, 0.3, 0.6, json!({}));
        s.feed(&read(5.0), T);
        s.feed(&read(5.0 + 0.09 * sign), T + 600);
        assert_eq!(level(&mut s, T + 600), "watch", "0.54 an hour");
        // The other way is no danger.
        let mut s = lone("flood", test, 0.3, 0.6, json!({}));
        s.feed(&read(5.0), T);
        s.feed(&read(5.0 - 2.0 * sign), T + 600);
        assert_eq!(level(&mut s, T + 600), "normal");
        // What was measured over an hour ago no longer counts.
        let mut s = lone("flood", test, 0.3, 0.6, json!({}));
        s.feed(&read(5.0), T);
        s.feed(&read(9.0), T + 3601);
        assert_eq!(level(&mut s, T + 3601), "normal");
    }
}

#[test]
fn an_alarm_clears_after_one_more_good_reading_than_it_took() {
    let mut n = unit();
    for s in 0..2 {
        smoke(&mut n, FIRE_A, 9.0, T + 60 * s);
    }
    let level = |n: &mut Node, t| level(&mut n.sensors, t);
    assert_eq!(level(&mut n, T + 60), "warning");
    for s in 2..4 {
        smoke(&mut n, FIRE_A, 1.0, T + 60 * s);
        assert_eq!(level(&mut n, T + 60 * s), "warning", "two are not enough");
    }
    smoke(&mut n, FIRE_A, 1.0, T + 240);
    assert_eq!(level(&mut n, T + 240), "normal");
}

#[test]
fn silence_is_noticed_after_its_own_limit_and_is_no_all_clear() {
    let mut s = lone(
        "wildfire",
        "above",
        3.0,
        8.0,
        json!({ "silent_after_min": 10 }),
    );
    let d = s.feed(&read(9.0), T).unwrap();
    assert_eq!(d.since, T);
    let lost = |s: &Sensors, t| s.evidence(t)[0].lost;
    assert!(s.evidence(T + 600)[0].working && lost(&s, T + 600).is_none());
    assert!(!s.evidence(T + 601)[0].working);
    assert_eq!(lost(&s, T + 601), Some(T), "probably burnt");
    // For six hours it keeps the event open.
    let open = |s: &mut Sensors, t| !s.view(t)["detections"].as_array().unwrap().is_empty();
    assert!(open(&mut s, T + 6 * 3600 - 1));
    assert!(!open(&mut s, T + 6 * 3600));
    // A sensor that saw nothing and fell silent says nothing.
    let mut s = lone(
        "wildfire",
        "above",
        3.0,
        8.0,
        json!({ "silent_after_min": 10 }),
    );
    s.feed(&read(1.0), T);
    assert_eq!(lost(&s, T + 601), None);
    assert_eq!(s.evidence(T)[0].since, None);
    assert!((s.evidence(T)[0].limit - 8.0).abs() < 1e-9);
}

#[test]
fn a_jolt_counts_for_five_minutes_and_an_event_closes_after_thirty() {
    let quake = || lone("earthquake", "above", 0.02, 0.1, json!({}));
    let open = |s: &mut Sensors, t| !s.view(t)["detections"].as_array().unwrap().is_empty();
    let mut s = quake();
    s.feed(&read(0.2), T).unwrap();
    assert!(open(&mut s, T + 1799));
    assert!(!open(&mut s, T + 1800), "a jolt does not last");
    // Smoke does, while the sensor still says so.
    let mut s = lone(
        "wildfire",
        "above",
        3.0,
        8.0,
        json!({ "silent_after_min": 60 }),
    );
    s.feed(&read(9.0), T).unwrap();
    assert!(open(&mut s, T + 3599));
    // The start of an alarm moves only after a pause of more than half an hour.
    s.feed(&read(9.0), T + 1800);
    assert_eq!(s.evidence(T + 1800)[0].since, Some(T));
    s.feed(&read(9.0), T + 3601);
    assert_eq!(s.evidence(T + 3601)[0].since, Some(T + 3601));
    assert_eq!(s.evidence(T + 3601 + 3 * 3600)[0].since, None);
}

#[test]
fn each_hazard_has_its_own_reach_and_suggestion() {
    for (hazard, reach_km, radius, code) in [
        ("wildfire", 3.0, 3_000, 101),
        ("flood", 20.0, 2_000, 103),
        ("earthquake", 50.0, 20_000, 104),
        ("storm", 20.0, 10_000, 102),
        ("industrial", 3.0, 1_500, 102),
        ("other", 3.0, 1_000, 102),
    ] {
        for (share, together) in [(0.98, true), (1.02, false)] {
            let other = 39.0 + reach_km * share / 111.1949;
            let one = |id: &str, lat: f64| {
                json!({ "id": id, "name": id, "hazard": hazard, "at": [lat, 22.0],
                    "rules": [{ "field": "v", "test": "above", "watch": 1, "warning": 2, "readings": 1 }] })
            };
            let list = json!([one(FIRE_A, 39.0), one(FIRE_B, other)]);
            let mut s = Sensors::load(&list.to_string()).unwrap();
            assert_eq!((s.len(), s.is_empty()), (2, false));
            let one = s.feed(&read(3.0), T).unwrap();
            assert_eq!((one.radius_m, one.code), (radius, code), "{hazard}");
            let mut r = read(3.0);
            r.id = FIRE_B.into();
            let two = s.feed(&r, T).unwrap();
            assert_eq!(two.confirmed, together, "{hazard}");
            if together {
                // Centred between the two, with both inside.
                let half = reach_km * share * 500.0;
                let want = f64::from(radius) + half;
                let r = f64::from(two.radius_m);
                assert!(r >= want - 1.0 && r <= want + 101.0, "{r} {want}");
                assert_eq!(two.radius_m % 100, 0);
                let mid = f64::midpoint(39.0, other);
                assert!((f64::from(two.centre.lat_e6) / 1e6 - mid).abs() < 1e-5);
            }
        }
    }
    assert!(Sensors::default().is_empty());
}

#[test]
fn a_reported_fire_is_followed_as_it_moves_and_closed_by_hand() {
    let seen = |lat: f64, at| Sighting {
        at: Position::from_degrees(lat, 22.0).unwrap(),
        seen: at,
        within_m: 100.0,
    };
    let km = 1.0 / 111.194_9;
    let mut s = Sensors::default();
    let first = s.report_fire(seen(39.0, T), T);
    assert_eq!((first.confirmed, first.code, first.since), (false, 101, T));
    // 3 m a second for 1,000 s, and 100 m of doubt at each end: 3.2 km.
    let near = s.report_fire(seen(39.0 + 3.19 * km, T + 1000), T + 1000);
    assert_eq!(near.track, [seen(39.0, T)]);
    let far = s.report_fire(seen(39.0 - 3.21 * km, T + 1000), T + 1000);
    assert!(far.track.is_empty(), "another fire");
    let third = s.report_fire(seen(39.0 + 3.5 * km, T + 2000), T + 2000);
    assert_eq!(third.track.len(), 2, "its whole path");
    assert!(near.id != first.id && far.id != near.id);

    assert!(s.close(first.id, T));
    assert!(!s.close(first.id, T) && !s.close(99, T));
    assert_eq!(s.detections().len(), 3);
    let open = |s: &mut Sensors, t| s.view(t)["detections"].as_array().unwrap().len();
    assert_eq!(open(&mut s, T + 1000 + 12 * 3600 - 1), 3);
    assert_eq!(open(&mut s, T + 1000 + 12 * 3600), 1);
}

#[test]
fn a_person_and_a_sensor_confirm_each_other() {
    let mut s = lone("wildfire", "above", 3.0, 8.0, json!({}));
    let at = Position::from_degrees(39.01, 22.0).unwrap();
    let seen = Sighting {
        at,
        seen: T,
        within_m: 100.0,
    };
    let told = s.report_fire(seen, T);
    let d = s.feed(&read(9.0), T + 60).unwrap();
    assert!(d.confirmed && d.id == told.id);
    assert_eq!(d.centre, at, "the person saw it; the sensor only smelt it");
    // A detection by sensors cannot be closed by hand.
    let mut s = lone("wildfire", "above", 3.0, 8.0, json!({}));
    let d = s.feed(&read(9.0), T).unwrap();
    assert!(!s.close(d.id, T));
}

#[test]
fn readings_are_taken_only_from_sound_messages() {
    let get = |event, body: Value| Reading::parse(event, &body);
    let device = json!({ "devEui": "A840410000000001" });
    // A frame with no decoded values says what is missing.
    assert!(get(Some("up"), json!({ "deviceInfo": device })).is_err());
    assert!(get(None, json!({ "deviceInfo": device }))
        .unwrap()
        .is_none());
    let status = |more: Value| {
        let mut b = json!({ "deviceInfo": device, "batteryLevel": 64.4 });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        get(Some("status"), b).unwrap().unwrap().battery
    };
    assert_eq!(status(json!({})), Some(64));
    assert_eq!(status(json!({ "externalPowerSource": true })), None);
    assert_eq!(status(json!({ "batteryLevelUnavailable": true })), None);
    assert_eq!(status(json!({ "batteryLevel": 101 })), None);
    for bad in [json!({}), json!({ "id": FIRE_A }), json!({ "values": {} })] {
        assert!(get(None, bad).is_err());
    }
    // Fifteen minutes on the way is the most, and no number breaks the sum.
    let at = |t: u64| {
        let mut s = lone("wildfire", "above", 3.0, 8.0, json!({}));
        let mut r = read(9.0);
        r.at = Some(t);
        s.feed(&r, T).is_some()
    };
    assert!(at(T - 900) && !at(T - 901) && at(u64::MAX));
    // Yes and no are values too. Anything else is none.
    let mut s = lone("other", "above", 0.5, 1.0, json!({}));
    let mut r = read(0.0);
    for (v, alarm) in [
        (json!("9"), false),
        (json!(null), false),
        (json!(true), true),
    ] {
        r.values = json!({ "v": v });
        assert_eq!(s.feed(&r, T).is_some(), alarm);
    }
}

#[test]
fn limits_in_a_list_must_make_sense() {
    let load = |test: &str, watch: Value, warning: Value| {
        let list = json!([{ "id": FIRE_A, "name": "A", "hazard": "flood", "at": [39.0, 22.0],
            "rules": [{ "field": "v", "test": test, "watch": watch, "warning": warning }] }]);
        Sensors::load(&list.to_string()).is_ok()
    };
    assert!(load("above", json!(3), json!(8)) && !load("above", json!(8), json!(3)));
    assert!(load("below", json!(8), json!(3)) && !load("below", json!(3), json!(8)));
    assert!(load("above", json!(0.2), json!(0.5)) && !load("above", json!(0.5), json!(0.2)));
    assert!(load("above", json!(3), json!(3)), "one limit for both");
    assert!(!load("above", json!(null), json!(3)));
}

#[test]
fn every_reported_fire_reaches_112_whoever_sent_others() {
    let mut n = unit();
    for i in 0..80 {
        let s = Sighting {
            at: Position::from_degrees(39.0, 22.0).unwrap(),
            seen: T,
            within_m: 100.0,
        };
        n.report_fire(s, T + i).unwrap();
    }
    let all = n.store().reports(100).unwrap();
    assert_eq!(all.len(), 80);
    assert!(all.iter().all(|r| !r.doubtful));
}

const DOSE: &str = "a840410000000051";

#[test]
fn radiation_is_reported_and_suggests_staying_inside() {
    let mut n = unit();
    let dose = |n: &mut Node, v: f64, t| feed(n, DOSE, json!({ "dose_rate": v }), t);
    // Rain washes natural radon down, which can double the usual 0.1.
    for i in 0..20 {
        assert!(dose(&mut n, 0.22, T + 60 * i).is_none());
    }
    assert!(dose(&mut n, 4.0, T + 1300).is_none());
    assert!(dose(&mut n, 4.1, T + 1360).is_none());
    let d = dose(&mut n, 4.2, T + 1420).unwrap();
    assert_eq!(
        (d.hazard, d.code, d.confirmed),
        (Hazard::Radiation, 106, false)
    );
    assert_eq!(d.line(), "Ραδιενέργεια: Ραδιενέργεια ανατολικά");
    assert!(
        phryktoria::codes::lookup(d.code)
            .unwrap()
            .en
            .contains("indoors")
            || phryktoria::codes::lookup(d.code)
                .unwrap()
                .en
                .contains("inside")
    );
    assert!(
        n.on_air().is_empty(),
        "the public hears only from two officers"
    );
}

#[test]
fn a_slip_between_micro_and_nano_is_caught() {
    let good = |unit: &str, watch: f64, warning: f64| {
        let rule = json!({ "field": "d", "unit": unit, "test": "above", "watch": watch, "warning": warning });
        let list = json!([{ "id": DOSE, "name": "R", "hazard": "radiation", "at": [39.0, 23.0], "rules": [rule] }]);
        Sensors::load(&list.to_string()).is_ok()
    };
    assert!(good("µSv/h", 0.3, 1.0) && good("μSv/h", 0.3, 1.0) && good("nSv/h", 300.0, 1000.0));
    assert!(!good("nSv/h", 0.3, 1.0) && !good("µSv/h", 300.0, 1100.0) && !good("", 0.3, 1.0));
    assert!(
        !good("cpm", 100.0, 300.0),
        "counts say nothing without the detector's factor"
    );
}
