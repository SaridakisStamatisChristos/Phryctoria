//! How well does the wind at one station follow from the others?
//! `cargo run --release --example wind_check`
use phryktoria::{
    fire::Wind,
    region::Region,
    replay::FireTest,
    wind::{Hills, Station, Stations},
    wire::Position,
};
use std::path::Path;

/// Mean errors of direction in degrees and of speed in m/s.
fn errors(r: &Region, v: &FireTest, hills: Option<&Hills>) -> Vec<(String, f64, f64)> {
    let all: Vec<Station> = r
        .wind
        .iter()
        .zip(&v.winds)
        .map(|(w, list)| Station {
            at: w
                .at
                .and_then(|a| Some(r.grid.metres(Position::from_degrees(a[0], a[1])?))),
            read: list
                .iter()
                .map(|(t, [speed, from])| {
                    let (speed, from) = (*speed, *from);
                    (*t, Wind { speed, from })
                })
                .collect(),
        })
        .collect();
    (0..all.len())
        .filter_map(|i| {
            let others: Vec<Station> = (0..all.len())
                .filter(|j| *j != i)
                .map(|j| all[j].clone())
                .collect();
            let others = Stations(others);
            let (mut turn, mut speed, mut n) = (0.0, 0.0, 0.0);
            for (t, is) in &all[i].read {
                let told = others.wind(hills, *t, all[i].at?)?;
                let off = told.heading() - is.heading();
                turn += off.sin().atan2(off.cos()).to_degrees().abs();
                speed += (told.speed - is.speed).abs();
                n += 1.0;
            }
            Some((r.wind[i].sensor.clone(), turn / n, speed / n))
        })
        .collect()
}

/// Root mean square of what separates two stations: degrees and logarithm of speed.
fn apart(v: &FireTest) -> [f64; 3] {
    let mut s = [0.0; 3];
    for i in 0..v.winds.len() {
        for j in i + 1..v.winds.len() {
            for (t, a) in &v.winds[i] {
                let near = v.winds[j].iter().min_by_key(|b| b.0.abs_diff(*t));
                if let Some((u, b)) = near.filter(|b| b.0.abs_diff(*t) <= 1800) {
                    let _ = u;
                    if a[0] > 2.0 && b[0] > 2.0 {
                        let off = (a[1] - b[1] + 540.0).rem_euclid(360.0) - 180.0;
                        s[0] += off * off;
                        s[1] += (a[0] / b[0]).ln().powi(2);
                        s[2] += 1.0;
                    }
                }
            }
        }
    }
    s
}

fn main() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    for name in ["tubbs-2017-measured", "valley-2015-measured"] {
        let v = FireTest::load(&data, name).expect("the data is complete");
        let hills = Hills::new(&v.region);
        println!("{name}: mean error from the other stations");
        let (flat, hilly) = (
            errors(&v.region, &v, None),
            errors(&v.region, &v, Some(&hills)),
        );
        for (a, b) in flat.iter().zip(&hilly) {
            let on = v
                .region
                .wind
                .iter()
                .find(|w| w.sensor == a.0)
                .and_then(|w| w.at);
            let at = on
                .and_then(|a| Position::from_degrees(a[0], a[1]))
                .map(|p| v.region.grid.metres(p));
            let seen = at.and_then(|m| hills.column(m)).is_some();
            println!(
                "  {}  flat {:>3.0} degrees {:.1} m/s   hills {:>3.0} degrees {:.1} m/s   {}",
                a.0,
                a.1,
                a.2,
                b.1,
                b.2,
                if seen { "on the map" } else { "beyond the map" }
            );
        }
    }
    let sums = ["tubbs-2017-measured", "valley-2015-measured"]
        .map(|n| apart(&FireTest::load(&data, n).expect("the data is complete")));
    for s in sums
        .iter()
        .chain([&std::array::from_fn(|i| sums[0][i] + sums[1][i])])
    {
        println!(
            "two stations differ by {:.0} degrees and {:.2} in the logarithm of speed ({} pairs)",
            (s[0] / s[2]).sqrt(),
            (s[1] / s[2]).sqrt(),
            s[2]
        );
    }
}
