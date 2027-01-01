//! The tests on real fires the model was never adjusted to:
//! `cargo run --release --example fire_tests camp-2018 [FACTOR TURN] [--flat] [--one]`
//!
//! FACTOR makes every measured wind stronger and TURN turns it, in degrees.
//! `--flat` leaves the hills out, `--one` uses the first weather station only.
use phryktoria::replay::{clock, FireTest, FIRE_TESTS};
use std::path::Path;

fn hm(t: u64, day: u64) -> String {
    let s = (t - day) % 86_400;
    format!("{:02}:{:02}", s / 3600, s / 60 % 60)
}

fn main() {
    let name = std::env::args().nth(1).unwrap_or_default();
    if !FIRE_TESTS.contains(&name.as_str()) {
        eprintln!("Name one of {FIRE_TESTS:?}");
        std::process::exit(2);
    }
    let mut v = FireTest::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("data"), &name)
        .expect("the data is complete");
    let arg = |n| std::env::args().nth(n).and_then(|a| a.parse::<f64>().ok());
    let wind = [arg(2).unwrap_or(1.0), arg(3).unwrap_or(0.0)];
    let has = |a: &str| std::env::args().any(|b| a == b);
    let region = std::sync::Arc::get_mut(&mut v.region).expect("nobody else has it yet");
    region.hills &= !has("--flat");
    if has("--one") {
        region.wind.truncate(1);
        v.winds.truncate(1);
    }
    let hm = |t| hm(t, v.day);
    if std::env::args().any(|a| a == "--json") {
        let f: Vec<_> = v.cases.iter().filter_map(|c| v.forecast(c, wind)).collect();
        println!(
            "{}",
            serde_json::json!({ "day": v.day, "grid": v.region.grid, "fire": f })
        );
        return;
    }
    println!(
        "{} weather stations, wind times {}, turned by {} degrees",
        v.winds.len(),
        wind[0],
        wind[1]
    );
    let g = v.region.grid;
    let [w, h] = g.cell_m();
    for c in &v.cases {
        let f = v.forecast(c, wind).expect("a forecast");
        println!(
            "\n{}  area {} m around {:?}",
            hm(f.made),
            f.radius_m,
            f.centre
        );
        let names = c.reached.iter().map(|(n, t)| (n, Some(t)));
        for (name, real) in names.chain(c.not_reached.iter().map(|n| (n, None))) {
            let real = real.map_or("not in 3 h".into(), |t| {
                hm(v.day + clock(t).expect("a time"))
            });
            match f.risks.iter().find(|r| &r.place == name) {
                None => println!("  {name:<24} real {real:<11} forecast: under 10%"),
                Some(r) => println!(
                    "  {name:<24} real {real:<11} forecast {:>3}%  earliest {}  likely {}  latest {}",
                    r.chance,
                    hm(r.soonest),
                    r.likely.map_or("-".into(), hm),
                    r.latest.map_or("-".into(), hm)
                ),
            }
        }
        let start = g.metres(
            phryktoria::wire::Position::from_degrees(c.from[0], c.from[1]).expect("a place"),
        );
        for z in f.zones.iter().filter(|z| z.within_min > 0) {
            let cells: Vec<usize> = z
                .cells
                .iter()
                .flat_map(|[r, a, b]| {
                    (*a..=*b).map(move |c| usize::from(*r) * g.cols + usize::from(c))
                })
                .collect();
            let hit = v
                .burnt
                .as_ref()
                .map(|b| cells.iter().filter(|c| b[**c]).count());
            let head = cells
                .iter()
                .map(|c| {
                    let m = g.middle(*c);
                    (m[0] - start[0]).hypot(m[1] - start[1])
                })
                .fold(0.0, f64::max);
            let share = hit.map_or(String::new(), |h| {
                format!(
                    ", {:.0}% of it burnt",
                    100.0 * h as f64 / cells.len().max(1) as f64
                )
            });
            println!(
                "  within {:>3} min: {:>5.0} ha{share}; reaches {:.1} km",
                z.within_min,
                cells.len() as f64 * w * h / 1e4,
                head / 1000.0
            );
        }
    }
}
