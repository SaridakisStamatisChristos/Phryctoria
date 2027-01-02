//! Replays of two real disasters, to test the forecasts on recorded events.
//!
//! - The fire of eastern Attica, 23 July 2018, which reached Mati.
//! - The flash flood of Mandra, 15 November 2017, on the Soures torrent.
//!
//! Each forecast sees only what was known at its time. Nothing in the models was
//! fitted to these events. `data/README.md` lists every source and every choice.

use crate::{
    alert::Hazard,
    forecast::{Forecast, Forecaster},
    region::{Fuel, Grid, Region, RegionError},
    sensors::{Reading, Sensors, Sighting},
    wire::Position,
    Time,
};
use serde::Deserialize;
use serde_json::json;
use std::{collections::BTreeMap, path::Path, sync::Arc};

/// 23 July 2018, 00:00 in Greece (UTC+3).
pub const MATI_DAY: Time = 1_532_293_200;
/// 14 November 2017, 12:00 UTC.
pub const MANDRA_NOON: Time = 1_510_660_800;
pub const MATI_START: [f64; 2] = [38.039_91, 23.951_91];

#[derive(Debug, thiserror::Error)]
pub enum ReplayError {
    #[error(transparent)]
    Region(#[from] RegionError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Sensors(#[from] crate::sensors::SensorError),
    #[error("{0} is damaged")]
    Data(&'static str),
}
type Result<T> = std::result::Result<T, ReplayError>;

/// Seconds since midnight of `HH:MM`.
pub fn clock(s: &str) -> Option<Time> {
    let (h, m) = s.split_once(':')?;
    Some(h.parse::<Time>().ok()? * 3600 + m.parse::<Time>().ok()? * 60)
}

#[derive(Debug, Clone, Deserialize)]
pub struct Observed {
    pub place: String,
    pub at: String,
    pub about_min: u32,
}

pub struct Mati {
    pub region: Arc<Region>,
    pub observed: Vec<Observed>,
    /// Ground inside the burnt area mapped from satellite by EFFIS.
    pub burnt: Vec<bool>,
    /// Mean wind from each moment on: seconds since midnight, m/s, degrees.
    wind: Vec<(Time, f64, f64)>,
}

impl Mati {
    pub fn load(data: &Path) -> Result<Self> {
        let dir = data.join("mati-2018");
        let region = Arc::new(Region::load(&dir.join("region.json"))?);
        let read = |n: &str| std::fs::read_to_string(dir.join(n));
        let wind = read("wind.csv")?
            .lines()
            .skip(1)
            .map(|l| {
                let mut f = l.split(',');
                Some((
                    clock(f.next()?)?,
                    f.next()?.parse().ok()?,
                    f.next()?.parse().ok()?,
                ))
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(ReplayError::Data("wind.csv"))?;
        let burnt = burnt(&region.grid, &read("burnt-effis.json")?)?;
        Ok(Self {
            region,
            observed: serde_json::from_str(&read("observed.json")?)?,
            burnt,
            wind,
        })
    }

    /// The forecast at a time of day, from the phone call at 16:41 and the wind
    /// measured until then.
    pub fn forecast(&self, at: Time, turn: f64) -> Option<Forecast> {
        let mut f = Forecaster::new(self.region.clone());
        let mut s = Sensors::default();
        let source = self.region.wind.first()?;
        let mut t = self.wind.first()?.0;
        while t <= at {
            let w = self.wind.iter().rev().find(|w| w.0 <= t)?;
            let mut values = serde_json::Map::new();
            values.insert(source.speed.clone(), json!(w.1));
            values.insert(source.from.clone(), json!(w.2 + turn));
            f.observe(
                &Reading {
                    id: source.sensor.clone(),
                    values: values.into(),
                    battery: None,
                    at: None,
                },
                MATI_DAY + t,
            );
            t += 600;
        }
        let now = MATI_DAY + at;
        let seen = Sighting {
            at: Position::from_degrees(MATI_START[0], MATI_START[1])?,
            seen: MATI_DAY + clock("16:41")?,
            within_m: 300.0,
        };
        s.report_fire(seen, now);
        f.next(s.detections(), &s.evidence(now), now)?.run()
    }
}

/// One forecast of a test. Hours run past 24 into the next day.
#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    pub at: String,
    pub seen: String,
    pub from: [f64; 2],
    pub within_m: f64,
    /// Places the fire reached within three hours, with the time.
    pub reached: BTreeMap<String, String>,
    pub not_reached: Vec<String>,
}

#[derive(Deserialize)]
struct TestFile {
    day: Time,
    /// One wind for the whole test, in m/s and degrees.
    #[serde(default)]
    wind: Option<[f64; 2]>,
    /// Or what each station of the region measured: time, m/s and degrees.
    #[serde(default)]
    winds: Vec<Vec<(String, f64, f64)>>,
    cases: Vec<Case>,
}

/// A real fire that was never used to adjust the model. The rules of each test
/// were written down before its first run, in the `PROTOCOL` files in `data`.
pub struct FireTest {
    pub region: Arc<Region>,
    /// Local midnight of the first day.
    pub day: Time,
    /// For each weather station, readings of speed in m/s and the direction the
    /// wind blows from, in degrees.
    pub winds: Vec<Vec<(Time, [f64; 2])>>,
    pub cases: Vec<Case>,
    /// Ground inside the mapped outline of the fire, if there is a map.
    pub burnt: Option<Vec<bool>>,
}

/// Every such fire, by the name of its folder in `data`.
pub const FIRE_TESTS: [&str; 11] = [
    "varnavas-2024",
    "camp-2018",
    "marshall-2021",
    "tubbs-2017",
    "valley-2015",
    "varympompi-2021",
    "penteli-2022",
    "kouvaras-2023",
    "kryoneri-2025",
    "tubbs-2017-measured",
    "valley-2015-measured",
];

impl FireTest {
    pub fn load(data: &Path, name: &str) -> Result<Self> {
        let dir = data.join(name);
        let region = Arc::new(Region::load(&dir.join("region.json"))?);
        let test: TestFile =
            serde_json::from_str(&std::fs::read_to_string(dir.join("test.json"))?)?;
        let outline = dir.join("burnt.json");
        let burnt = if outline.exists() {
            Some(burnt(&region.grid, &std::fs::read_to_string(outline)?)?)
        } else {
            None
        };
        let mut winds = Vec::new();
        for list in &test.winds {
            let list: Option<Vec<_>> = list
                .iter()
                .map(|(t, speed, from)| Some((test.day + clock(t)?, [*speed, *from])))
                .collect();
            winds.push(list.ok_or(ReplayError::Data("test.json"))?);
        }
        if let Some(wind) = test.wind {
            let hours = |h: Time| (test.day + h * 600, wind);
            winds = vec![(0..240).map(hours).collect()];
        }
        if winds.len() != region.wind.len() {
            return Err(ReplayError::Data("test.json"));
        }
        Ok(Self {
            day: test.day,
            winds,
            cases: test.cases,
            burnt,
            region,
        })
    }

    /// The forecast of one case. `change` makes every wind stronger by a factor
    /// and turns it by some degrees: `[1.0, 0.0]` leaves it as measured.
    pub fn forecast(&self, case: &Case, change: [f64; 2]) -> Option<Forecast> {
        let now = self.day + clock(&case.at)?;
        let (mut f, mut s) = (Forecaster::new(self.region.clone()), Sensors::default());
        for (source, list) in self.region.wind.iter().zip(&self.winds) {
            for (t, [speed, from]) in list.iter().filter(|r| r.0 <= now) {
                let mut values = serde_json::Map::new();
                values.insert(source.speed.clone(), json!(speed * change[0]));
                values.insert(source.from.clone(), json!(from + change[1]));
                let reading = Reading {
                    id: source.sensor.clone(),
                    values: values.into(),
                    battery: None,
                    at: None,
                };
                f.observe(&reading, *t);
            }
        }
        // Every report until now, as an operator would have entered them.
        let mut last = None;
        for c in &self.cases {
            let seen = self.day + clock(&c.seen)?;
            if seen > now {
                break;
            }
            let fire = Sighting {
                at: Position::from_degrees(c.from[0], c.from[1])?,
                seen,
                within_m: c.within_m,
            };
            let d = s.report_fire(fire, now);
            if let Some(before) = last.replace(d.id) {
                s.close(before, now);
            }
        }
        f.next(s.detections(), &s.evidence(now), now)?.run()
    }
}

/// Cells whose middle lies inside the mapped outline.
fn burnt(g: &Grid, rings: &str) -> Result<Vec<bool>> {
    let rings: Vec<Vec<[f64; 2]>> = serde_json::from_str(rings)?;
    Ok((0..g.len())
        .map(|c| {
            let lon = g.corner[1] + ((c % g.cols) as f64 + 0.5) * g.step[1];
            let lat = g.corner[0] + ((c / g.cols) as f64 + 0.5) * g.step[0];
            rings.iter().filter(|r| inside(r, lon, lat)).count() % 2 == 1
        })
        .collect())
}

fn inside(ring: &[[f64; 2]], x: f64, y: f64) -> bool {
    let mut odd = false;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            odd = !odd;
        }
    }
    odd
}

pub struct Mandra {
    pub region: Arc<Region>,
    /// Basin-average rain in mm/h, every ten minutes from 14 November 12:00 UTC.
    pub rain: Vec<f64>,
}

impl Mandra {
    const GAUGE: &'static str = "a8404100000017a1";
    /// Surveyed peak at the section, in m3/s: lowest, best and highest estimate.
    pub const PEAK: [f64; 3] = [141.0, 170.0, 203.0];
    /// The peak came between these moments (UTC), according to the survey.
    pub const PEAK_AT: [Time; 2] = [
        MANDRA_NOON + 17 * 3600 + 600,
        MANDRA_NOON + 17 * 3600 + 2400,
    ];

    pub fn load(data: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(data.join("mandra-2017/rain.csv"))?;
        let rain = text
            .lines()
            .skip(1)
            .map(|l| l.split_once(',')?.1.parse().ok())
            .collect::<Option<Vec<f64>>>()
            .ok_or(ReplayError::Data("rain.csv"))?;
        // Only the torrent matters here, so the ground around it is a plain slope.
        let grid = Grid {
            cols: 40,
            rows: 40,
            step: [0.0005, 0.0006],
            corner: [38.07, 23.47],
        };
        let point = |lon: f64, bed: f64| json!({ "at": [38.08, lon], "bed": bed, "width": 33.0, "bank": 2.5, "plain": 0.0 });
        let file = serde_json::from_value(json!({
            "name": "Χείμαρρος Σούρες, Μάνδρα", "height": "", "fuel": "", "places": [],
            "river": {
                "path": [point(23.4705, 136.1), point(23.4876, 122.0)],
                "roughness": [0.053, 0.09],
                "inflows": [{ "joins_m": 0.0, "area_km2": 17.01, "length_m": 8500.0, "drop_m": 700.0 }],
                "gauges": [{ "sensor": "a8404100000017b1", "field": "distance", "along_m": 1400.0, "above_bed": 6.0 }],
                "rain": [{ "sensor": Self::GAUGE, "field": "rain_rate" }]
            }
        }))?;
        let (height, fuel) = (vec![150.0; grid.len()], vec![Fuel::None; grid.len()]);
        Ok(Self {
            region: Arc::new(Region::new(file, grid, height, fuel)?),
            rain,
        })
    }

    /// The forecast at a moment, from the rain measured until then.
    pub fn forecast(&self, now: Time) -> Option<Forecast> {
        let list = json!([{ "id": Self::GAUGE, "name": "Βροχή", "hazard": Hazard::Flood, "at": [38.08, 23.48],
            "rules": [{ "field": "rain_rate", "test": "above", "watch": 10, "warning": 20 }] }]);
        let mut s = Sensors::load(&list.to_string()).ok()?;
        let mut f = Forecaster::new(self.region.clone());
        for (k, mm) in self.rain.iter().enumerate() {
            let t = MANDRA_NOON + 600 * k as Time;
            if t > now {
                break;
            }
            let r = Reading {
                id: Self::GAUGE.into(),
                values: json!({ "rain_rate": mm }),
                battery: None,
                at: None,
            };
            f.observe(&r, t);
            s.feed(&r, t);
        }
        f.next(s.detections(), &s.evidence(now), now)?.run()
    }
}
