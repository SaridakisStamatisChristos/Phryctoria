//! An invented valley for drills: pine hills, a steep river, villages and a
//! beach. It lies in the open sea on purpose, so nobody takes it for a real place.

use crate::{
    region::{
        distance, write_grid, Fuel, Gauge, Grid, Inflow, Place, RainSource, Region, RegionError,
        RegionFile, RiverFile, RiverPoint, WindSource,
    },
    rng::Rng,
};
use serde_json::{json, Value};

const COLS: usize = 240;
const ROWS: usize = 160;
const CELL_M: f64 = 50.0;
const CORNER: [f64; 2] = [38.52, 24.90];

/// Weather stations: on the plain, on the western ridge and in the east.
pub const WEATHER: [&str; 3] = ["a8404100000000f0", "a8404100000000f1", "a8404100000000f2"];
pub const WEATHER_KM: [[f64; 2]; 3] = [[3.5, 3.9], [3.3, 7.3], [9.9, 5.2]];
pub const RAIN: [&str; 2] = ["a8404100000000e1", "a8404100000000e2"];
pub const GAUGES: [&str; 2] = ["a8404100000000d1", "a8404100000000d2"];

const GAUGE_M: [f64; 2] = [1_500.0, 5_300.0];

/// Kilometres from the south-west corner, height of the bed, width, bank.
const RIVER: [([f64; 2], f64, f64, f64); 9] = [
    ([9.7, 7.9], 236.0, 12.0, 2.2),
    ([8.7, 6.9], 176.0, 14.0, 2.2),
    ([8.0, 5.7], 128.0, 16.0, 2.1),
    ([6.95, 5.0], 88.0, 18.0, 2.0),
    ([6.6, 3.9], 58.0, 20.0, 2.0),
    ([5.75, 3.15], 34.0, 22.0, 1.9),
    ([5.6, 2.2], 18.0, 24.0, 1.8),
    ([5.0, 1.45], 7.0, 26.0, 1.7),
    ([4.85, 0.7], 0.5, 30.0, 1.6),
];
const PLACES: [(&str, [f64; 2], u32, f64); 5] = [
    ("Άνω Χωριό", [6.72, 5.36], 240, 200.0),
    ("Ράχη", [3.4, 3.7], 310, 250.0),
    ("Κάτω Χωριό", [5.42, 2.6], 680, 250.0),
    ("Κατασκήνωση", [9.4, 3.9], 120, 150.0),
    ("Παραλία", [4.5, 1.25], 1450, 350.0),
];
/// Smoke sensors in the western pine forest and a few in the eastern one.
const SMOKE: [[f64; 2]; 14] = [
    [2.6, 6.3],
    [3.2, 6.1],
    [3.8, 6.2],
    [4.4, 6.0],
    [5.0, 6.2],
    [2.9, 5.6],
    [3.5, 5.5],
    [4.1, 5.4],
    [4.7, 5.5],
    [3.3, 4.8],
    [4.0, 4.7],
    [8.7, 5.0],
    [9.3, 5.2],
    [9.9, 5.0],
];

fn grid() -> Grid {
    let m = 111_320.0;
    let dy = CELL_M / m;
    let mid: f64 = CORNER[0] + dy * ROWS as f64 / 2.0;
    Grid {
        cols: COLS,
        rows: ROWS,
        step: [dy, CELL_M / (m * mid.to_radians().cos())],
        corner: CORNER,
    }
}
fn degrees(km: [f64; 2]) -> [f64; 2] {
    let p = grid().position([km[0] * 1000.0, km[1] * 1000.0]);
    p.map_or(CORNER, |p| {
        [f64::from(p.lat_e6) * 1e-6, f64::from(p.lon_e6) * 1e-6]
    })
}

/// Smooth random hills: a few layers of blended lattice values.
fn hills(at: [f64; 2], layers: u32, seed: u64) -> f64 {
    let corner = |x: f64, y: f64, l: u32| {
        let key =
            (x as i64 as u64).wrapping_mul(73_856_093) ^ (y as i64 as u64).wrapping_mul(19_349_663);
        Rng::new(key ^ seed.wrapping_mul(83_492_791) ^ u64::from(l) << 40).unit()
    };
    let soft = |t: f64| t * t * (3.0 - 2.0 * t);
    let (mut sum, mut size, mut share) = (0.0, 1.0, 0.5);
    for l in 0..layers {
        let (x, y) = (at[0] * size, at[1] * size);
        let (fx, fy) = (soft(x - x.floor()), soft(y - y.floor()));
        let c = |i: f64, j: f64| corner(x.floor() + i, y.floor() + j, l);
        let low = c(0.0, 0.0) + (c(1.0, 0.0) - c(0.0, 0.0)) * fx;
        let high = c(0.0, 1.0) + (c(1.0, 1.0) - c(0.0, 1.0)) * fx;
        sum += share * (low + (high - low) * fy);
        size *= 2.0;
        share *= 0.5;
    }
    sum
}

fn file() -> RegionFile {
    let point = |(at, bed, width, bank): ([f64; 2], f64, f64, f64)| RiverPoint {
        at: degrees(at),
        bed,
        width,
        bank,
        plain: 130.0 + 110.0 * (1.0 - bed / 236.0),
    };
    RegionFile {
        name: "Κοιλάδα άσκησης".into(),
        height: "height.asc".into(),
        fuel: "fuel.asc".into(),
        places: PLACES
            .iter()
            .map(|(name, at, people, radius_m)| Place {
                name: (*name).into(),
                at: degrees(*at),
                people: *people,
                radius_m: *radius_m,
            })
            .collect(),
        wind: WEATHER
            .iter()
            .zip(WEATHER_KM)
            .map(|(id, at)| WindSource {
                sensor: (*id).into(),
                speed: "wind_speed".into(),
                from: "wind_direction".into(),
                at: Some(degrees(at)),
            })
            .collect(),
        hills: true,
        river: Some(RiverFile {
            path: RIVER.into_iter().map(point).collect(),
            roughness: [0.045, 0.09],
            inflows: vec![
                Inflow {
                    joins_m: 0.0,
                    area_km2: 27.0,
                    length_m: 9_200.0,
                    drop_m: 760.0,
                },
                Inflow {
                    joins_m: 3_400.0,
                    area_km2: 9.0,
                    length_m: 4_800.0,
                    drop_m: 430.0,
                },
            ],
            gauges: vec![
                Gauge {
                    sensor: GAUGES[0].into(),
                    field: "distance".into(),
                    along_m: GAUGE_M[0],
                    above_bed: 6.0,
                },
                Gauge {
                    sensor: GAUGES[1].into(),
                    field: "distance".into(),
                    along_m: GAUGE_M[1],
                    above_bed: 6.0,
                },
            ],
            rain: RAIN
                .iter()
                .map(|s| RainSource {
                    sensor: (*s).into(),
                    field: "rain_rate".into(),
                })
                .collect(),
        }),
    }
}

fn build() -> (Grid, Vec<f32>, Vec<Fuel>) {
    let g = grid();
    let near_river = |p: [f64; 2]| {
        let (mut best, mut bed) = (f64::INFINITY, 0.0);
        for w in RIVER.windows(2) {
            let (a, b) = (w[0].0, w[1].0);
            let d = [b[0] - a[0], b[1] - a[1]];
            let share = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1])
                / (d[0] * d[0] + d[1] * d[1]))
                .clamp(0.0, 1.0);
            let away = distance(p, [a[0] + d[0] * share, a[1] + d[1] * share]);
            if away < best {
                (best, bed) = (away, w[0].1 + (w[1].1 - w[0].1) * share);
            }
        }
        (best * 1000.0, bed)
    };
    let mut height = Vec::with_capacity(g.len());
    let mut fuel = Vec::with_capacity(g.len());
    for c in 0..g.len() {
        let m = g.middle(c);
        let p = [m[0] / 1000.0, m[1] / 1000.0];
        let (river_m, bed) = near_river(p);
        let shore = 0.72 + 0.22 * (p[0] * 0.9).sin() - 0.10 * (p[0] * 2.3 + 1.0).cos();
        let inland = p[1] - shore;
        let (slow, fine) = (hills([p[0] * 0.55, p[1] * 0.55], 4, 7), hills(p, 4, 11));
        let ridge = 1.0 - (2.0 * hills([p[0] * 0.8 + 3.0, p[1] * 0.8], 4, 31) / 0.94 - 1.0).abs();
        let up = (inland / 2.5).clamp(0.0, 1.0);
        let open = 2.0
            + 42.0 * inland.max(0.0)
            + up * (190.0 * slow + 150.0 * ridge * ridge + 45.0 * fine);
        let floor = bed + 1.75 + 0.0035 * river_m;
        let side = ((river_m - 230.0) / 900.0).clamp(0.0, 1.0);
        let side = side * side * (3.0 - 2.0 * side);
        let land = floor + (open.max(floor) - floor) * side;
        let z = if inland <= 0.0 {
            0.0
        } else if river_m < 30.0 {
            bed
        } else {
            land.max(0.6)
        };
        let village = PLACES
            .iter()
            .any(|v| distance(p, v.1) * 1000.0 < v.3 * (0.85 + 0.3 * fine));
        let green = hills([p[0] * 1.4, p[1] * 1.4], 3, 23);
        fuel.push(if inland <= 0.0 || river_m < 30.0 || village {
            Fuel::None
        } else if river_m < 330.0 || inland < 1.3 {
            if green > 0.62 {
                Fuel::Grass
            } else {
                Fuel::Farmland
            }
        } else if inland > 2.0 && green > 0.34 {
            Fuel::Forest
        } else {
            Fuel::Shrub
        });
        height.push(z as f32);
    }
    (g, height, fuel)
}

pub fn region() -> Result<Region, RegionError> {
    let (g, height, fuel) = build();
    Region::new(file(), g, height, fuel)
}

/// The sensors of the valley, as a unit's sensor list.
pub fn sensors() -> Value {
    let mut list: Vec<Value> = SMOKE
        .iter()
        .enumerate()
        .map(|(i, at)| {
            json!({ "id": smoke_id(i), "name": format!("Δάσος {}", i + 1), "hazard": "wildfire", "at": degrees(*at), "silent_after_min": 5,
                "rules": [{ "field": "co", "unit": "ppm", "test": "above", "watch": 3, "warning": 8 }] })
        })
        .collect();
    for (i, (id, name)) in GAUGES.iter().zip(["Άνω γέφυρα", "Κάτω γέφυρα"]).enumerate()
    {
        let at = gauge_km(i);
        list.push(json!({ "id": id, "name": name, "hazard": "flood", "at": degrees(at), "rules": [
            { "field": "distance", "unit": "m", "test": "below", "watch": 5.0, "warning": 4.4 },
            { "field": "distance", "unit": "m", "test": "fall_per_hour", "watch": 0.5, "warning": 1.0 }] }));
    }
    for (id, name, at) in [
        (RAIN[0], "Βροχόμετρο Βουνό", [9.9, 7.5]),
        (RAIN[1], "Βροχόμετρο Πλαγιά", [7.9, 7.0]),
    ] {
        list.push(json!({ "id": id, "name": name, "hazard": "flood", "at": degrees(at), "rules": [
            { "field": "rain_rate", "unit": "mm/h", "test": "above", "watch": 20, "warning": 40 }] }));
    }
    let names = ["Μετεωρολογικός", "Άνεμος Κορυφή", "Άνεμος Ανατολικά"];
    for ((id, name), at) in WEATHER.iter().zip(names).zip(WEATHER_KM) {
        list.push(json!({ "id": id, "name": name, "hazard": "storm", "at": degrees(at), "rules": [
            { "field": "wind_speed", "unit": "m/s", "test": "above", "watch": 20, "warning": 27 }] }));
    }
    Value::Array(list)
}
pub fn smoke_id(i: usize) -> String {
    format!("a84041000000{:04x}", i + 1)
}
pub fn smoke_at(g: &Grid) -> Vec<[f64; 2]> {
    let [w, h] = g.cell_m();
    // The grid is built from whole kilometres, so its own metres fit exactly.
    SMOKE
        .iter()
        .map(|p| [p[0] * 1000.0 / CELL_M * w, p[1] * 1000.0 / CELL_M * h])
        .collect()
}
/// The bridge that carries a gauge: a point so many metres down the river.
fn gauge_km(i: usize) -> [f64; 2] {
    let mut left = GAUGE_M[i] / 1000.0;
    for w in RIVER.windows(2) {
        let (a, b) = (w[0].0, w[1].0);
        let long = distance(a, b);
        if left <= long {
            let share = left / long;
            return [a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share];
        }
        left -= long;
    }
    RIVER[RIVER.len() - 1].0
}

/// The files a unit reads: region, two grids and the sensor list.
pub fn files() -> Vec<(&'static str, String)> {
    let (g, height, fuel) = build();
    let region = serde_json::to_string_pretty(&file()).unwrap_or_default();
    vec![
        ("region.json", region),
        (
            "height.asc",
            write_grid(&g, |c| format!("{:.1}", height[c])),
        ),
        ("fuel.asc", write_grid(&g, |c| (fuel[c] as u8).to_string())),
        ("sensors.json", format!("{:#}", sensors())),
    ]
}
