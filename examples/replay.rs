//! Replays two real disasters: `cargo run --release --example replay`
use phryktoria::replay::{clock, Mandra, Mati, MANDRA_NOON, MATI_DAY};
use std::path::Path;

fn hm(t: u64, zero: u64) -> String {
    let s = (t - zero) % 86_400;
    format!("{:02}:{:02}", s / 3600, s / 60 % 60)
}

/// All forecasts as JSON, for the page that shows them.
fn json(data: &Path) {
    let m = Mati::load(data).expect("the data is complete");
    let f = Mandra::load(data).expect("the data is complete");
    let fire: Vec<_> = ["16:45", "17:15", "17:45", "18:15"]
        .iter()
        .filter_map(|t| m.forecast(clock(t)?, 0.0))
        .collect();
    let flood: Vec<_> = (0..=10)
        .filter_map(|k| f.forecast(MANDRA_NOON + (870 + 15 * k) * 60))
        .collect();
    println!(
        "{}",
        serde_json::json!({ "day": MATI_DAY, "noon": MANDRA_NOON, "grid": m.region.grid, "fire": fire, "flood": flood, "rain": f.rain })
    );
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--json") {
        return json(&Path::new(env!("CARGO_MANIFEST_DIR")).join("data"));
    }
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    let m = Mati::load(&data).expect("the data is complete");
    println!("FIRE, eastern Attica, 23 July 2018. Local time.");
    let turn = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(0.0);
    for at in ["16:45", "17:15", "17:45", "18:15"] {
        let now = clock(at).expect("a time");
        let f = m.forecast(now, turn).expect("a forecast");
        println!("\n{at}  area {} m around {:?}", f.radius_m, f.centre);
        for o in &m.observed {
            let real = clock(&o.at).expect("a time");
            if real <= now {
                continue;
            }
            match f.risks.iter().find(|r| r.place == o.place) {
                None => println!("  {:<26} real {}  forecast: under 10%", o.place, o.at),
                Some(r) => println!(
                    "  {:<26} real {}  forecast {:>3}%  earliest {}  likely {}  latest {}",
                    o.place,
                    o.at,
                    r.chance,
                    hm(r.soonest, MATI_DAY),
                    r.likely.map_or("-".into(), |t| hm(t, MATI_DAY)),
                    r.latest.map_or("-".into(), |t| hm(t, MATI_DAY))
                ),
            }
        }
        for z in f.zones.iter().filter(|z| z.within_min > 0) {
            let g = m.region.grid;
            let mut said = vec![false; g.len()];
            z.cells.iter().for_each(|[r, a, b]| {
                (*a..=*b).for_each(|c| said[usize::from(*r) * g.cols + usize::from(c)] = true)
            });
            let count = |f: &dyn Fn(usize) -> bool| (0..g.len()).filter(|c| f(*c)).count() as f64;
            let (hit, all, truth) = (
                count(&|c| said[c] && m.burnt[c]),
                count(&|c| said[c]),
                count(&|c| m.burnt[c]),
            );
            println!("  within {:>3} min: {:.0} ha forecast, holds {:.0}% of the ground that burnt; {:.0}% of it did burn", z.within_min, all * 0.16, 100.0 * hit / truth, 100.0 * hit / all.max(1.0));
        }
    }
    let m = Mandra::load(&data).expect("the data is complete");
    println!("\nFLOOD, Soures torrent at Mandra, 15 November 2017. UTC.\nSurveyed peak {:?} m3/s, between {} and {}", Mandra::PEAK, hm(Mandra::PEAK_AT[0], MANDRA_NOON - 43_200), hm(Mandra::PEAK_AT[1], MANDRA_NOON - 43_200));
    for min in [700, 780, 900, 930, 960, 990, 1020] {
        let now = MANDRA_NOON + min * 60;
        match m.forecast(now) {
            None => println!("  {}  no alarm yet", hm(now, MANDRA_NOON - 43_200)),
            Some(f) => {
                let c = &f.crests[0];
                println!(
                    "  {}  peak {:.0} to {:.0}, likely {:.0} m3/s, between {} and {}, likely {}",
                    hm(now, MANDRA_NOON - 43_200),
                    c.flow[0],
                    c.flow[2],
                    c.flow[1],
                    hm(c.at[0], MANDRA_NOON - 43_200),
                    hm(c.at[2], MANDRA_NOON - 43_200),
                    hm(c.at[1], MANDRA_NOON - 43_200)
                )
            }
        }
    }
}
