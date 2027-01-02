//! The fire and river models against known results, and forecasts end to end.

mod common;
use common::*;
use phryktoria::{
    alert::{Hazard, Kind},
    drill::{ground, Scenario, Truth, What, World},
    fire::{head_speed, slope_factor, speed_along, Blaze, FuelBed, Wind},
    flood::{self, Torrent},
    forecast::Forecaster,
    region::{Fuel, Grid, Region, RegionFile},
    rng::Rng,
    sensors::{Reading, Sensors},
    sos::Source,
};
use serde_json::json;
use std::{f64::consts::PI, sync::Arc};

const WEST: Wind = Wind {
    speed: 10.0,
    from: 270.0,
};

/// A plain of forest, 20 by 10 km, with changes to some cells.
fn plain(change: impl Fn(usize, usize, &mut f32, &mut Fuel)) -> Region {
    let step = 50.0 / 111_320.0;
    let grid = Grid {
        cols: 400,
        rows: 200,
        step: [step, step],
        corner: [-100.0 * step, 20.0],
    };
    let mut height = vec![100.0; grid.len()];
    let mut fuel = vec![Fuel::Forest; grid.len()];
    for c in 0..grid.len() {
        change(c % 400, c / 400, &mut height[c], &mut fuel[c]);
    }
    let file: RegionFile =
        serde_json::from_value(json!({ "name": "", "height": "", "fuel": "", "places": [] }))
            .unwrap();
    Region::new(file, grid, height, fuel).unwrap()
}
const START: usize = 100 * 400 + 50;

// ---- fire ----

#[test]
fn speeds_follow_the_published_rules() {
    assert!((head_speed(WEST) - 1.0).abs() < 1e-9); // 10% of the wind
    assert!((speed_along(WEST, 0.0) - 1.0).abs() < 1e-9);
    assert!((slope_factor(10.0) - 2.0).abs() < 0.01); // doubles every 10 degrees up
    assert!((slope_factor(-10.0) - 2.0 / 3.0).abs() < 0.01); // and kataburn down
    assert!(slope_factor(-30.0) > 0.5);
}

#[test]
fn on_a_plain_the_fire_is_the_ellipse_of_its_wind() {
    let r = plain(|_, _, _, _| ());
    let t = 7200.0;
    let at = FuelBed::new(&r).arrivals(START, 0.0, &[(0.0, WEST)], 1.0, t);
    // Exact area of the ellipse: length is head plus back run, width the widest.
    let (head, back) = (speed_along(WEST, 0.0), speed_along(WEST, PI));
    let lb = 1.0 + 0.0012 * 36f64.powf(2.154);
    let long = (head + back) * t;
    let exact = PI / 4.0 * long * long / lb;
    let burnt = at.iter().filter(|a| a.is_finite()).count() as f64 * 2500.0;
    assert!((burnt / exact - 1.0).abs() < 0.1, "{burnt} {exact}");
    let far = |keep: &dyn Fn(usize) -> bool| {
        (0..at.len())
            .filter(|c| at[*c].is_finite() && keep(*c))
            .map(|c| c % 400)
            .max()
            .unwrap()
    };
    assert!((far(&|_| true) - 50).abs_diff((head * t / 50.0) as usize) <= 1);
}

#[test]
fn a_river_stops_the_fire_and_a_new_wind_turns_it() {
    let r = plain(|x, _, _, f| {
        if x == 90 {
            *f = Fuel::None;
        }
    });
    let bed = FuelBed::new(&r);
    let at = bed.arrivals(START, 0.0, &[(0.0, WEST)], 1.0, 20_000.0);
    assert!((0..at.len()).all(|c| c % 400 <= 90 || at[c].is_infinite()));

    let open = FuelBed::new(&plain(|_, _, _, _| ()));
    let south = Wind {
        speed: 10.0,
        from: 180.0,
    };
    let turned = open.arrivals(START, 0.0, &[(0.0, WEST), (1800.0, south)], 1.0, 5400.0);
    let north = (100 + 60) * 400 + 50 + 30;
    assert!(turned[north].is_finite());
    assert!(open.arrivals(START, 0.0, &[(0.0, WEST)], 1.0, 5400.0)[north].is_infinite());
}

#[test]
fn the_drills_fire_keeps_the_rules_pace() {
    let r = plain(|_, _, _, _| ());
    let bed = FuelBed::new(&r);
    let run = |seed| {
        let (mut b, mut rng) = (Blaze::new(r.grid.len()), Rng::new(seed));
        b.ignite(START, 0.0);
        (1..=1080).for_each(|i| b.advance(&bed, WEST, f64::from(i) * 5.0, &mut rng));
        let far = (0..r.grid.len())
            .filter(|c| b.arrived[*c].is_finite())
            .map(|c| c % 400)
            .max();
        (far.unwrap() - 50) as f64 * 50.0 / 5400.0
    };
    let mean = (0..6).map(run).sum::<f64>() / 6.0;
    assert!((0.8..1.2).contains(&mean), "{mean} m/s");
}

// ---- flood ----

#[test]
fn runoff_and_depth_match_hand_calculations() {
    // Curve number 80 and 100 mm of rain: S = 63.5 mm, runoff = 87.3²/150.8.
    assert!((flood::runoff_mm(100.0, 80.0) - 50.54).abs() < 0.05);
    assert_eq!(flood::runoff_mm(10.0, 80.0), 0.0);
    let u = flood::unit_hydrograph(3600.0, 120.0);
    assert!((u.iter().sum::<f64>() - 1.0).abs() < 1e-9);
    let top = (0..u.len()).max_by(|a, b| u[*a].total_cmp(&u[*b])).unwrap();
    assert!((top as f64 * 120.0 - 3600.0).abs() <= 240.0);
    let r = ground::region().unwrap();
    let river = r.river.as_ref().unwrap();
    for reach in &river.reaches {
        for q in [1.0, 40.0, 300.0] {
            let d = flood::depth(reach, river.file.roughness, q);
            assert!((flood::flow(reach, river.file.roughness, d) - q).abs() < 0.01 * q);
        }
    }
}

#[test]
fn no_water_appears_or_vanishes_on_the_way_down() {
    let r = ground::region().unwrap();
    let river = r.river.as_ref().unwrap();
    let rain: Vec<f64> = (0..720)
        .map(|k| if (30..90).contains(&k) { 60.0 } else { 0.0 })
        .collect();
    let q = flood::hydrograph(&river.file.inflows[0], &rain, 60.0, 80.0, 1.0);
    let volume = |q: &[f64]| q.iter().sum::<f64>() * 60.0;
    let fell = flood::runoff_mm(60.0, 80.0) * 1e-3 * river.file.inflows[0].area_km2 * 1e6;
    assert!((volume(&q) / fell - 1.0).abs() < 0.01);
    let out = flood::route(river, &[(0, q.clone())], 60.0, river.file.roughness);
    let last = out.last().unwrap();
    assert!((volume(last) / fell - 1.0).abs() < 0.01);
    assert!(out.iter().flatten().all(|q| *q >= 0.0 && q.is_finite()));
    // The wave arrives later and lower than it began.
    let peak = |q: &[f64]| (0..q.len()).max_by(|a, b| q[*a].total_cmp(&q[*b])).unwrap();
    assert!(peak(last) > peak(&q) && last[peak(last)] <= q[peak(&q)]);

    let mut t = Torrent::new(river);
    for k in 0..(8 * 720) {
        let mm = if k < 720 { 70.0 } else { 0.0 };
        t.advance(river, &[mm, mm], &[80.0, 80.0], 5.0);
        assert!(t.depth.iter().all(|d| (0.0..10.0).contains(d)));
    }
    assert!(t.depth.iter().all(|d| *d < 0.5), "the river falls again");
}

// ---- region files ----

#[test]
fn the_written_region_reads_back_and_damage_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in ground::files() {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let file = dir.path().join("region.json");
    let (a, b) = (Region::load(&file).unwrap(), ground::region().unwrap());
    assert!(a.grid == b.grid && a.fuel == b.fuel && a.places.len() == 5);
    assert!(a
        .height
        .iter()
        .zip(&b.height)
        .all(|(x, y)| (x - y).abs() <= 0.051));
    let list = std::fs::read_to_string(dir.path().join("sensors.json")).unwrap();
    assert_eq!(Sensors::load(&list).unwrap().len(), 21);

    let fuel = std::fs::read_to_string(dir.path().join("fuel.asc")).unwrap();
    for broken in [
        fuel.replacen("ncols 240", "ncols 241", 1),
        fuel.replacen("ncols 240", "ncols 9999999", 1),
        fuel.replacen("\n0 ", "\n9 ", 1),
        fuel.replacen("\n0 ", "\nnan ", 1),
        fuel[..fuel.len() / 2].to_owned(),
        String::new(),
    ] {
        std::fs::write(dir.path().join("fuel.asc"), broken).unwrap();
        assert!(Region::load(&file).is_err());
    }
}

// ---- drills: the whole chain ----

fn world(s: Scenario, seed: u64) -> World {
    let mut w = World::new(s, seed, T).unwrap();
    if s == Scenario::Wildfire {
        assert!(w.truth.ignite(Truth::START_M, Truth::START_AT));
    }
    w
}
fn until_named(w: &mut World) {
    for _ in 0..120 {
        w.run(60).unwrap();
        if w.events
            .iter()
            .any(|e| matches!(e.what, What::Forecast { .. }))
        {
            return;
        }
    }
    panic!("no place was ever named");
}

#[test]
fn villages_are_warned_before_fire_and_flood_arrive() {
    for (s, least) in [(Scenario::Wildfire, 20), (Scenario::Flood, 30)] {
        for seed in 1..=3 {
            let mut w = world(s, seed);
            until_named(&mut w);
            w.run(240).unwrap();
            assert!(!w.sign(0).unwrap() && w.sign(1).unwrap());
            w.forecasts = false; // the alert is out; only the event goes on
            w.run(3 * 3600).unwrap();
            let reached: Vec<_> = w.fates.iter().filter(|f| f.reached.is_some()).collect();
            assert!(!reached.is_empty(), "{s:?} {seed}: nothing happened");
            for f in reached {
                let ahead = f.reached.unwrap() - f.warned.expect("warned");
                assert!(ahead >= least * 60, "{s:?} {seed}: only {ahead} s");
            }
        }
    }
}

#[test]
fn nothing_goes_on_air_without_two_officers() {
    let mut w = world(Scenario::Wildfire, 1);
    until_named(&mut w);
    assert!(!w.sign(0).unwrap());
    assert!(!w.sign(0).unwrap(), "one officer does not count twice");
    w.forecasts = false;
    w.run(2 * 3600).unwrap();
    assert!(w.units.iter().all(|u| u.on_air().is_empty()));
    assert!(w.fates.iter().all(|f| f.warned.is_none()));
    assert!(w.sign(1).unwrap());
    w.run(60).unwrap();
    for u in &w.units {
        let warning = &u.on_air()[0]; // it crossed the lossy mesh
        assert_eq!(warning.message_identifier, 4380);
        assert!(warning.el.starts_with("ΑΣΚΗΣΗ"));
    }
}

#[test]
fn reports_wait_for_the_satellite_and_then_reach_112() {
    let mut w = world(Scenario::Wildfire, 1);
    w.set_satellite(false);
    until_named(&mut w);
    w.run(600).unwrap();
    assert!(w.centre.store().reports(50).unwrap().is_empty());
    w.set_satellite(true);
    w.run(600).unwrap();
    let there = w.centre.store().reports(50).unwrap();
    assert!(there.iter().all(|r| r.report.source == Source::Sensor));
    let forecast = there
        .iter()
        .find(|r| r.report.text.starts_with("Πρόβλεψη: Ράχη"));
    assert!(forecast.is_some(), "{there:?}");
    assert_eq!(
        w.units[1].store().queued().unwrap(),
        0,
        "receipts came back"
    );
}

#[test]
fn a_growing_fire_calls_for_an_update() {
    let mut w = world(Scenario::Wildfire, 1);
    until_named(&mut w);
    w.sign(0).unwrap();
    w.sign(1).unwrap();
    let mut updated = false;
    for _ in 0..150 {
        w.run(60).unwrap();
        if w.view().unwrap()["draft"].is_object() {
            w.sign(0).unwrap();
            updated |= w.sign(1).unwrap();
        }
    }
    let live = w.units[1].live_alerts(w.now()).unwrap();
    assert!(live.len() == 1, "an update replaces the alert");
    assert_eq!(updated, live[0].kind == Kind::Update);
    for i in (0..5).filter(|i| w.truth.reached(*i)) {
        let p = &w.truth.region.places[i];
        let at = phryktoria::wire::Position::from_degrees(p.at[0], p.at[1]).unwrap();
        assert!(
            live[0].centre.distance_m(at) <= f64::from(live[0].radius_m),
            "{}",
            p.name
        );
    }
}

#[test]
fn burnt_sensors_are_no_all_clear() {
    let mut w = world(Scenario::Wildfire, 1);
    w.forecasts = false;
    w.run(150 * 60).unwrap();
    let burnt = w.units[1].sensors.evidence(w.now());
    assert!(burnt.iter().filter(|e| e.lost.is_some()).count() >= 3);
    assert_eq!(w.units[1].sensors.detections().len(), 1);
    let told = w
        .events
        .iter()
        .filter(|e| matches!(&e.what, What::Detected { .. }));
    assert_eq!(told.count(), 1, "one fire is one detection");
}

#[test]
fn without_wind_there_is_no_guess() {
    let mut n = node(0);
    n.sensors = Sensors::load(&ground::sensors().to_string()).unwrap();
    n.forecaster = Some(Forecaster::new(Arc::new(ground::region().unwrap())));
    let feed = |n: &mut phryktoria::node::Node, id: &str, values, at| {
        let r = Reading::parse(None, &json!({ "id": id, "values": values }))
            .unwrap()
            .unwrap();
        n.feed_sensor(&r, at).unwrap()
    };
    let id = ground::smoke_id(2);
    feed(&mut n, &id, json!({ "co": 20 }), T);
    assert!(feed(&mut n, &id, json!({ "co": 20 }), T + 60).is_some());
    assert!(n.next_forecast(T + 60).is_none());
    // Values that cannot be wind do not count as wind.
    for bad in [
        json!({ "wind_speed": 900, "wind_direction": 10 }),
        json!({ "wind_speed": "x" }),
        json!({ "wind_speed": -4, "wind_direction": 1 }),
    ] {
        feed(&mut n, ground::WEATHER[0], bad, T + 61);
    }
    assert!(n.next_forecast(T + 62).is_none());
    feed(
        &mut n,
        ground::WEATHER[0],
        json!({ "wind_speed": 10, "wind_direction": 5 }),
        T + 63,
    );
    let f = n.next_forecast(T + 64).expect("due now").run().unwrap();
    assert_eq!(f.hazard, Hazard::Wildfire);
    assert!(f.risks.iter().any(|r| r.place == "Ράχη" && r.threatened()));
    assert!(f
        .risks
        .iter()
        .all(|r| r.soonest <= r.likely.unwrap_or(u64::MAX)));
    assert_eq!(
        n.accept_forecast(f.clone(), T + 64).unwrap().len(),
        f.risks.iter().filter(|r| r.threatened()).count()
    );
    assert!(
        n.accept_forecast(f, T + 65).unwrap().is_empty(),
        "told once"
    );
    assert!(n.next_forecast(T + 66).is_none(), "not due again yet");
    assert!(n.on_air().is_empty());
}

// ---- real events ----

use phryktoria::{
    replay::{clock, FireTest, Mandra, Mati, MANDRA_NOON, MATI_DAY},
    sensors::Sighting,
    wire::Position,
};
fn data() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data")
}

#[test]
fn the_2018_fire_is_foreseen_from_the_first_call() {
    if !data().join("mati-2018/height.asc").exists() {
        eprintln!("skipped: the two map files are not in the public repository");
        return;
    }
    let m = Mati::load(&data()).unwrap();
    let f = m.forecast(clock("16:45").unwrap(), 0.0).unwrap();
    for o in &m.observed {
        let r = f.risks.iter().find(|r| r.place == o.place).expect("named");
        let real = MATI_DAY + clock(&o.at).unwrap();
        assert!(r.threatened(), "{} has only {}%", o.place, r.chance);
        assert!(
            r.soonest <= real,
            "{} was reached before the earliest time",
            o.place
        );
        assert!(r
            .latest
            .is_none_or(|t| real <= t + 60 * u64::from(o.about_min)));
        assert!(
            f.centre.distance_m(r.at) <= f64::from(f.radius_m),
            "{} is outside the alert",
            o.place
        );
    }
}

#[test]
fn the_2017_flood_is_foreseen_before_its_crest() {
    let m = Mandra::load(&data()).unwrap();
    assert!(
        (m.rain.iter().sum::<f64>() / 6.0 - 194.0).abs() < 1.0,
        "the published total"
    );
    let at = |min: u64| m.forecast(MANDRA_NOON + min * 60).unwrap().crests.remove(0);
    let early = at(930); // 03:30 UTC, more than an hour and a half ahead
    assert!(
        early.flow[0] < Mandra::PEAK[1] && Mandra::PEAK[1] < early.flow[2],
        "{early:?}"
    );
    let late = at(990); // 04:30 UTC
    assert!(
        (Mandra::PEAK[0]..=Mandra::PEAK[2]).contains(&late.flow[1]),
        "{late:?}"
    );
    assert!(
        late.at[0] <= Mandra::PEAK_AT[1] && Mandra::PEAK_AT[0] <= late.at[2],
        "{late:?}"
    );
}

#[test]
fn a_phone_call_is_enough_for_a_forecast() {
    let mut w = world(Scenario::Wildfire, 1);
    w.truth.step();
    w.run(120).unwrap(); // the wind is known, the sensors smell nothing
    let g = w.truth.region.grid;
    let s = Sighting {
        at: g.position(Truth::START_M).unwrap(),
        seen: w.now(),
        within_m: 300.0,
    };
    let now = w.now();
    let d = w.units[1].report_fire(s, now).unwrap();
    w.forecast().unwrap();
    let named = |w: &World| {
        w.outlook()
            .is_some_and(|f| f.risks.iter().any(|r| r.place == "Ράχη" && r.threatened()))
    };
    assert!(named(&w) && !d.confirmed);
    // Smoke at a sensor joins the same fire and confirms it.
    w.forecasts = false;
    w.run(1800).unwrap();
    let open = w.units[1].sensors.detections();
    assert!(
        open.len() == 1 && open[0].confirmed && open[0].sighting.is_some(),
        "{open:?}"
    );
    assert!(w.units.iter().all(|u| u.on_air().is_empty()));
    assert!(w.units[1].sensors.close(d.id, 0) && !w.units[1].sensors.close(d.id, 0));
    assert!(Position::from_degrees(91.0, 0.0).is_none());
}

/// The independent test, kept as it came out: no place that was reached is
/// missed, but at night some places are warned hours too early.
#[test]
fn the_2024_fire_misses_no_place_that_was_reached() {
    let v = FireTest::load(&data(), "varnavas-2024").unwrap();
    let (mut early, mut quiet, mut late) = (0, 0, 0);
    for case in &v.cases {
        let f = v.forecast(case, [1.0, 0.0]).unwrap();
        let risk = |name: &str| f.risks.iter().find(|r| r.place == name);
        for (name, at) in &case.reached {
            let r = risk(name).expect("named");
            let real = v.day + clock(at).unwrap();
            assert!(r.threatened(), "{name} has only {}%", r.chance);
            late = late.max(r.soonest.saturating_sub(real));
        }
        for name in &case.not_reached {
            match risk(name) {
                Some(r) if r.threatened() => early += 1,
                _ => quiet += 1,
            }
        }
    }
    assert_eq!((early, quiet), (3, 15));
    // The first houses of Penteli burnt 17 minutes before the earliest time.
    assert!(late < 20 * 60, "{late} s");
}

/// Fires the model was never adjusted to, kept as they came out. On grassland in
/// Colorado nothing is missed. In California embers lit Paradise far ahead of
/// the front. The first forecast still misses the town; the later ones, which
/// know the fire's path, warn.
#[test]
fn fires_abroad_are_recorded_as_they_came_out() {
    let score = |name: &str| {
        let v = FireTest::load(&data(), name).unwrap();
        let (mut found, mut missed, mut false_alarms) = (0, Vec::new(), 0);
        for case in &v.cases {
            let f = v.forecast(case, [1.0, 0.0]).unwrap();
            let alert = |p: &str| f.risks.iter().any(|r| r.place == p && r.threatened());
            for place in case.reached.keys() {
                if alert(place) {
                    found += 1;
                } else {
                    missed.push(place.clone());
                }
            }
            false_alarms += case.not_reached.iter().filter(|p| alert(p)).count();
        }
        (found, missed, false_alarms)
    };
    assert_eq!(score("marshall-2021"), (5, vec![], 1));
    let (found, missed, false_alarms) = score("camp-2018");
    assert_eq!((found, missed.len(), false_alarms), (5, 2, 0));
    assert!(missed.iter().all(|p| p.contains("Paradise")));
    // This fire turned west after running south. Version 0.8, which trusted the
    // path too much, also missed Coffey Park.
    assert_eq!(score("tubbs-2017"), (5, vec!["Fulton".to_owned()], 0));
    // The independent test of version 0.9. One station 9 km away had a west
    // wind, and the fire ran south-east.
    let (found, missed, false_alarms) = score("valley-2015");
    assert_eq!((found, missed.len(), false_alarms), (3, 4, 0));
    // The same two fires with what the stations really measured. For Tubbs the
    // estimate in its protocol was about twice too strong.
    assert_eq!(score("tubbs-2017-measured").0, 4);
    assert_eq!(score("valley-2015-measured").0, 3);
    // The independent test of version 0.10, with the wind of Athens airport.
    // Two of the four places found are right at the limit of 30%.
    let greek = |name: &str| {
        let (found, missed, needless) = score(name);
        (found, missed.len(), needless)
    };
    assert_eq!(greek("varympompi-2021"), (1, 0, 2));
    assert_eq!(greek("penteli-2022"), (2, 0, 3));
    assert_eq!(greek("kouvaras-2023"), (0, 1, 0));
    assert_eq!(greek("kryoneri-2025"), (1, 0, 3));
}

/// One unit hears three stations, and the fire's own surroundings decide which
/// counts most. An older region file with a single station still works.
#[test]
fn the_wind_comes_from_the_stations_around_the_fire() {
    let data = data().join("valley-2015");
    let text = std::fs::read_to_string(data.join("region.json")).unwrap();
    let file: RegionFile = serde_json::from_str(&text).unwrap();
    assert!(file.wind.len() == 1 && file.hills);
    let v = FireTest::load(&self::data(), "valley-2015-measured").unwrap();
    assert_eq!(v.region.wind.len(), 3);
    let f = v.forecast(&v.cases[0], [1.0, 0.0]).unwrap();
    // Konocti, 9 km away, had 10 m/s and Hawkeye, 15 km away, 3 m/s.
    let wind = f.wind.unwrap();
    assert!((3.5..10.0).contains(&wind.speed), "{wind:?}");
}
