//! Measures the forecasts against many random drills:
//! `cargo run --release --example check_forecast [RUNS]`
//!
//! The drill's fire and river follow other equations and hidden values than the
//! forecast, but share its basic physics. Good figures here show that the method
//! is sound, not that it is right about a real valley.

use phryktoria::{
    drill::{Scenario, World},
    fire::Wind,
    rng::Rng,
};

struct Row {
    chance: f64,
    came: bool,
    /// Predicted 10%, 50% and 90% times and the real one, in minutes from the forecast.
    times: Option<[f64; 4]>,
}

fn one(scenario: Scenario, seed: u64) -> Vec<(u64, Row)> {
    let mut rng = Rng::new(seed.wrapping_mul(7919));
    let mut w = World::new(scenario, seed, 1_800_000_000).expect("the valley is valid");
    if scenario == Scenario::Wildfire {
        w.truth.wind = Wind {
            speed: rng.range(6.0, 15.0),
            from: rng.range(-35.0, 45.0),
        };
        while !w
            .truth
            .ignite([rng.range(2600.0, 5200.0), rng.range(5800.0, 7200.0)], 300)
        {}
    } else {
        w.truth.rain = rng.range(45.0, 110.0);
    }
    w.forecasts = false;
    // Ask the forecast a few minutes after the event is confirmed, and later.
    let (mut confirmed, mut taken) = (None, Vec::new());
    for minute in 1..330u64 {
        w.run(60).expect("the drill runs");
        let sure = w.units[1].sensors.detections().iter().any(|d| d.confirmed);
        if sure && confirmed.is_none() {
            confirmed = Some(minute);
        }
        let Some(c) = confirmed else {
            if minute > 110 {
                return Vec::new();
            }
            continue;
        };
        if [5, 30, 60].contains(&(minute - c)) {
            w.forecast().expect("the forecast runs");
            if let Some(f) = w.outlook() {
                taken.push((minute - c, minute, f.clone()));
            }
        }
        let all_in = w.fates.iter().all(|f| f.reached.is_some());
        if minute >= c + 60 + 181 || (taken.len() == 3 && all_in) {
            break;
        }
    }
    let mut out = Vec::new();
    for (after, minute, f) in taken {
        for (i, p) in w.truth.region.places.iter().enumerate() {
            let real = w.fates[i].reached.map(|t| t as f64 / 60.0 - minute as f64);
            if real.is_some_and(|t| t <= 0.0) {
                continue; // it was there already
            }
            let came = real.is_some_and(|t| t <= 180.0);
            let min = |t: u64| (t as f64 - f.made as f64) / 60.0;
            let risk = f.risks.iter().find(|r| r.place == p.name);
            let times = risk.zip(real.filter(|_| came)).and_then(|(r, t)| {
                // Without a 90% time the forecast says "later than three hours".
                Some([
                    min(r.soonest),
                    min(r.likely?),
                    r.latest.map_or(181.0, min),
                    t,
                ])
            });
            out.push((
                after,
                Row {
                    chance: risk.map_or(0.0, |r| f64::from(r.chance) / 100.0),
                    came,
                    times,
                },
            ));
        }
    }
    out
}

fn main() {
    let runs: u64 = std::env::args()
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(60);
    for scenario in [Scenario::Wildfire, Scenario::Flood] {
        let next = std::sync::atomic::AtomicU64::new(1);
        let rows = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
                s.spawn(|| loop {
                    let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if seed > runs {
                        break;
                    }
                    let r = one(scenario, seed);
                    rows.lock().expect("no panics").extend(r);
                });
            }
        });
        let rows = rows.into_inner().expect("no panics");
        println!("\n{scenario:?}, {runs} random events");
        for after in [5, 30, 60] {
            let now: Vec<&Row> = rows.iter().filter(|r| r.0 == after).map(|r| &r.1).collect();
            let n = now.len().max(1) as f64;
            let brier = now
                .iter()
                .map(|r| (r.chance - f64::from(u8::from(r.came))).powi(2))
                .sum::<f64>()
                / n;
            let base = now.iter().filter(|r| r.came).count() as f64 / n;
            print!("  {after:>2} min after: {n:>4} places, {:.0}% reached, Brier {brier:.3} (always the average: {:.3})", base * 100.0, base * (1.0 - base));
            let share = |f: &dyn Fn(&&&Row) -> bool| {
                let some: Vec<_> = now.iter().filter(|r| f(r)).collect();
                let hit = some.iter().filter(|r| r.came).count();
                format!("{hit}/{}", some.len())
            };
            println!("\n      reached when the forecast said  <10%: {}   10-50%: {}   50-90%: {}   >90%: {}",
                share(&|r| r.chance < 0.1), share(&|r| (0.1..0.5).contains(&r.chance)),
                share(&|r| (0.5..0.9).contains(&r.chance)), share(&|r| r.chance >= 0.9));
            let t: Vec<[f64; 4]> = now.iter().filter_map(|r| r.times).collect();
            let m = t.len().max(1) as f64;
            let inside = t.iter().filter(|t| t[0] <= t[3] && t[3] <= t[2]).count();
            let early = t.iter().filter(|t| t[3] < t[0]).count();
            let bias = t.iter().map(|t| t[1] - t[3]).sum::<f64>() / m;
            let miss = t.iter().map(|t| (t[1] - t[3]).abs()).sum::<f64>() / m;
            println!("      times: {} checked, {inside} inside the 10-90% range, {early} earlier; median off by {miss:.0} min, bias {bias:+.0} min", t.len());
        }
    }
}
