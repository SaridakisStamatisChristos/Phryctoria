//! Who is in danger, and how soon.
//!
//! When sensors detect a fire or a flood, this module runs many versions of what
//! may be happening. It weighs each by how well it explains the readings, then
//! reports the share in which a place is reached, and when. The result helps two
//! officers decide. Like a detection, it never warns anyone by itself.

use crate::{
    alert::Hazard,
    fire::{head_speed, smoke_ppm, FuelBed, Spell, Wind},
    flood,
    region::{distance, Region},
    rng::Rng,
    sensors::{Detection, Evidence, Reading},
    wind::{between, Station, Stations},
    wire::Position,
    Time,
};
use serde::Serialize;
use std::{collections::VecDeque, sync::Arc};

/// How far ahead a forecast looks.
pub const AHEAD: Time = 3 * 3600;
/// Readings this old no longer matter.
const MEMORY: Time = 6 * 3600;
/// A fresh forecast is due this often at first, more rarely as the event grows
/// old, and always when another sensor joins.
const REPEAT: [Time; 2] = [180, 600];
/// Share of versions from which a place counts as threatened. Well under a half,
/// because a missed warning costs more than an early one.
const LIKELY: f64 = 0.3;
/// Share of versions from which a place is shown at all.
const POSSIBLE: f64 = 0.1;
/// How far the wind at the fire may swing from one ten minutes to the next, in
/// degrees. Too little makes a fire look like a narrow tongue: without it the
/// replay of 23 July 2018 missed Mati. How far it may differ from the stations
/// for good is in [`crate::wind::ALONE`].
const SWING: f64 = 15.0;
/// How much faster or slower than the rule a fire may run.
const PACE: f64 = 0.3;
/// How far a fire turns, in degrees, and changes its pace, as a logarithm, from
/// one reported stretch to the next. Seen at the Camp, Varnavas and Tubbs fires.
const TURNS: f64 = 20.0;
const CHANGES: f64 = 0.4;
/// Share of the versions that ignore the fire's path and keep to the station's
/// wind. A fire that ran one way for hours can still turn.
const UNTAUGHT: f64 = 0.5;
const FIRE_VERSIONS: usize = 480;
const FLOOD_VERSIONS: usize = 400;

type Series = VecDeque<(Time, f64)>;
fn remember(s: &mut Series, now: Time, v: f64) {
    s.push_back((now, v));
    while s.front().is_some_and(|r| r.0 + MEMORY < now) || s.len() > 2000 {
        s.pop_front();
    }
}
/// The last value at or before `t`.
fn value_at(s: &Series, t: Time) -> Option<f64> {
    let i = s.partition_point(|r| r.0 <= t);
    i.checked_sub(1).map(|i| s[i].1)
}

#[derive(Debug, Clone, Serialize)]
pub struct Risk {
    pub place: String,
    pub at: Position,
    pub people: u32,
    /// Share of the versions in which it is reached, in percent.
    pub chance: u8,
    /// Reached by then in one version out of ten, in half, and in nine of ten.
    pub soonest: Time,
    pub likely: Option<Time>,
    pub latest: Option<Time>,
}
impl Risk {
    pub fn threatened(&self) -> bool {
        f64::from(self.chance) >= LIKELY * 100.0
    }
    /// A line for the 112 desk, in Greek, that fits a report's 80 characters.
    pub fn line(&self, now: Time) -> String {
        let min = |t: Time| t.saturating_sub(now) / 60;
        let when = match (self.soonest <= now, self.latest.or(self.likely)) {
            (true, _) => "τώρα".to_owned(),
            (_, Some(l)) => format!("σε {}-{} λεπτά", min(self.soonest), min(l)),
            _ => format!("από {} λεπτά", min(self.soonest)),
        };
        let name: String = self.place.chars().take(28).collect();
        format!("Πρόβλεψη: {name} {when}, πιθανότητα {}%", self.chance)
    }
}

/// What a river will do at one gauge.
#[derive(Debug, Clone, Serialize)]
pub struct Crest {
    /// The gauge's sensor.
    pub gauge: String,
    /// Highest flow in m3/s: one version in ten stays below the first value, half
    /// below the second and nine in ten below the third.
    pub flow: [f64; 3],
    /// When it comes, in the same shares.
    pub at: [Time; 3],
}

/// Ground that is reached in at least three of ten versions.
#[derive(Debug, Clone, Serialize)]
pub struct Zone {
    pub within_min: u32,
    /// Cells of the region's grid as `[row, first column, last column]`.
    pub cells: Vec<[u16; 3]>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Forecast {
    pub detection: u64,
    pub hazard: Hazard,
    pub made: Time,
    /// Soonest first.
    pub risks: Vec<Risk>,
    pub zones: Vec<Zone>,
    /// Suggested area for an alert: the danger of the next hour and every
    /// threatened place.
    pub centre: Position,
    pub radius_m: u32,
    pub wind: Option<Wind>,
    /// Crests at the gauges, for floods.
    pub crests: Vec<Crest>,
}

struct Run {
    detection: u64,
    made: Time,
    sensors: usize,
    /// Places already reported to 112.
    told: Vec<String>,
    latest: Option<Forecast>,
}

/// Keeps what forecasts need, and decides when one is due.
pub struct Forecaster {
    region: Arc<Region>,
    bed: Arc<FuelBed>,
    wind: Stations,
    rain: Vec<Series>,
    level: Vec<Series>,
    runs: Vec<Run>,
}

impl Forecaster {
    pub fn new(region: Arc<Region>) -> Self {
        let river = region.river.as_ref().map(|r| &r.file);
        Self {
            bed: Arc::new(FuelBed::new(&region)),
            wind: Stations(
                region
                    .wind
                    .iter()
                    .map(|w| Station {
                        at: w.at.and_then(|a| {
                            Some(region.grid.metres(Position::from_degrees(a[0], a[1])?))
                        }),
                        read: VecDeque::new(),
                    })
                    .collect(),
            ),
            rain: vec![Series::new(); river.map_or(0, |r| r.rain.len())],
            level: vec![Series::new(); river.map_or(0, |r| r.gauges.len())],
            runs: Vec::new(),
            region,
        }
    }
    /// Drop every reading and forecast, when the clock they were dated by proved
    /// wrong.
    pub fn forget(&mut self) {
        for s in &mut self.wind.0 {
            s.read.clear();
        }
        for s in self.rain.iter_mut().chain(&mut self.level) {
            s.clear();
        }
        self.runs.clear();
    }
    pub fn region(&self) -> &Arc<Region> {
        &self.region
    }
    pub fn bed(&self) -> &Arc<FuelBed> {
        &self.bed
    }

    pub fn observe(&mut self, r: &Reading, now: Time) {
        let stations = self.region.wind.iter().zip(&mut self.wind.0);
        for (w, s) in stations.filter(|(w, _)| w.sensor == r.id) {
            if let (Some(speed), Some(from)) = (r.number(&w.speed), r.number(&w.from)) {
                if (0.0..90.0).contains(&speed) {
                    s.read.push_back((now, Wind { speed, from }));
                    while s.read.front().is_some_and(|r| r.0 + MEMORY < now) || s.read.len() > 2000
                    {
                        s.read.pop_front();
                    }
                }
            }
        }
        let Some(river) = &self.region.river else {
            return;
        };
        for (g, s) in river.file.gauges.iter().zip(&mut self.level) {
            if let Some(v) = r.number(&g.field).filter(|_| g.sensor == r.id) {
                remember(s, now, (g.above_bed - v).max(0.0));
            }
        }
        for (g, s) in river.file.rain.iter().zip(&mut self.rain) {
            if let Some(v) = r.number(&g.field).filter(|_| g.sensor == r.id) {
                remember(s, now, v.clamp(0.0, 400.0));
            }
        }
    }
    /// The wind in the middle of the map.
    pub fn wind_now(&self) -> Option<Wind> {
        let newest = |s: &Station| s.read.back().map(|r| r.0);
        let now = self.wind.0.iter().filter_map(newest).max()?;
        let g = &self.region.grid;
        let [w, h] = g.cell_m();
        let middle = [w * g.cols as f64 / 2.0, h * g.rows as f64 / 2.0];
        self.wind.wind(None, now, middle)
    }

    /// The next forecast to compute, if one is due. It needs no lock while it
    /// runs, because it takes along everything it uses.
    pub fn next(&mut self, open: &[Detection], seen: &[Evidence], now: Time) -> Option<Job> {
        self.runs
            .retain(|r| open.iter().any(|d| d.id == r.detection));
        for d in open {
            let known = self.runs.iter().position(|r| r.detection == d.id);
            let due = known.is_none_or(|i| {
                let r = &self.runs[i];
                r.made + ((now - d.since) / 5).clamp(REPEAT[0], REPEAT[1]) <= now
                    || r.sensors != d.sensors.len()
            });
            let possible = match d.hazard {
                // A camera may know only the direction of a fire.
                Hazard::Wildfire => !self.wind.is_empty() && d.place().is_some(),
                Hazard::Flood => self.rain.iter().any(|s| !s.is_empty()),
                _ => false,
            };
            if !due || !possible {
                continue;
            }
            let i = known.unwrap_or_else(|| {
                self.runs.push(Run {
                    detection: d.id,
                    made: 0,
                    sensors: 0,
                    told: Vec::new(),
                    latest: None,
                });
                self.runs.len() - 1
            });
            (self.runs[i].made, self.runs[i].sensors) = (now, d.sensors.len());
            return Some(Job {
                region: self.region.clone(),
                bed: self.bed.clone(),
                detection: d.clone(),
                seen: seen
                    .iter()
                    .filter(|e| e.hazard == d.hazard)
                    .cloned()
                    .collect(),
                wind: self.wind.clone(),
                rain: self.rain.clone(),
                level: self.level.clone(),
                now,
            });
        }
        None
    }

    /// Store a finished forecast. Returns the places that are newly threatened.
    pub fn keep(&mut self, f: Forecast) -> Vec<Risk> {
        let Some(run) = self.runs.iter_mut().find(|r| r.detection == f.detection) else {
            return Vec::new(); // the detection closed in the meantime
        };
        if run.latest.as_ref().is_some_and(|l| l.made > f.made) {
            return Vec::new();
        }
        let fresh: Vec<Risk> = f
            .risks
            .iter()
            .filter(|r| r.threatened() && !run.told.contains(&r.place))
            .cloned()
            .collect();
        run.told.extend(fresh.iter().map(|r| r.place.clone()));
        run.latest = Some(f);
        fresh
    }
    pub fn latest(&self, detection: u64) -> Option<&Forecast> {
        let run = self.runs.iter().find(|r| r.detection == detection)?;
        run.latest.as_ref()
    }
    pub fn all(&self) -> Vec<&Forecast> {
        self.runs.iter().filter_map(|r| r.latest.as_ref()).collect()
    }
}

/// Everything one forecast needs.
pub struct Job {
    region: Arc<Region>,
    bed: Arc<FuelBed>,
    detection: Detection,
    seen: Vec<Evidence>,
    wind: Stations,
    rain: Vec<Series>,
    level: Vec<Series>,
    now: Time,
}

/// Adds up versions: who is reached when, and which ground.
struct Tally {
    /// For each place, arrival times with weights.
    places: Vec<Vec<(f64, f64)>>,
    /// Weight that reaches each cell within each zone.
    ground: [Vec<f32>; 4],
    total: f64,
    crests: Vec<Crest>,
}
const ZONES_MIN: [u32; 4] = [0, 60, 120, 180];

impl Tally {
    fn new(places: usize, cells: usize) -> Self {
        Self {
            places: vec![Vec::new(); places],
            ground: std::array::from_fn(|_| vec![0.0; cells]),
            total: 0.0,
            crests: Vec::new(),
        }
    }
    /// When a given share of all versions has reached the place.
    fn by_share(&self, place: usize, share: f64) -> Option<f64> {
        let mut sum = 0.0;
        for (t, w) in &self.places[place] {
            sum += w / self.total;
            if sum >= share {
                return Some(*t);
            }
        }
        None
    }
}

impl Job {
    /// Compute the forecast. Takes up to a few seconds on a small computer.
    pub fn run(&self) -> Option<Forecast> {
        let mut rng = Rng::new(self.now ^ (self.detection.id << 32));
        let mut tally = match self.detection.hazard {
            Hazard::Wildfire => self.fire(&mut rng)?,
            Hazard::Flood => self.flood(&mut rng)?,
            _ => return None,
        };
        if tally.total <= 0.0 {
            return None;
        }
        tally
            .places
            .iter_mut()
            .for_each(|p| p.sort_by(|a, b| a.0.total_cmp(&b.0)));
        let clock = |t: f64| self.now.saturating_add_signed(t.round() as i64);
        let ahead = AHEAD as f64;
        let mut risks = Vec::new();
        for (i, p) in self.region.places.iter().enumerate() {
            let inside = tally.places[i].iter().filter(|a| a.0 <= ahead);
            let chance = inside.map(|a| a.1).sum::<f64>() / tally.total;
            let (Some(soonest), Some(at)) = (
                tally.by_share(i, POSSIBLE).filter(|t| *t <= ahead),
                Position::from_degrees(p.at[0], p.at[1]),
            ) else {
                continue;
            };
            let within = |share| {
                let t = tally.by_share(i, share).filter(|t| *t <= ahead);
                t.map(clock)
            };
            risks.push(Risk {
                place: p.name.clone(),
                at,
                people: p.people,
                chance: (chance * 100.0).round().min(100.0) as u8,
                soonest: clock(soonest),
                likely: within(0.5),
                latest: within(0.9),
            });
        }
        risks.sort_by_key(|r| (r.likely.unwrap_or(Time::MAX), r.soonest));
        let grid = &self.region.grid;
        let zones: Vec<Zone> = ZONES_MIN
            .iter()
            .zip(&tally.ground)
            .map(|(m, g)| Zone {
                within_min: *m,
                cells: grid.runs(|c| f64::from(g[c]) >= LIKELY * tally.total),
            })
            .collect();
        let (centre, radius_m) = self.area(&risks, &tally);
        Some(Forecast {
            detection: self.detection.id,
            hazard: self.detection.hazard,
            made: self.now,
            risks,
            zones,
            centre,
            radius_m,
            crests: std::mem::take(&mut tally.crests),
            wind: self.wind_at(self.now, self.region.grid.metres(self.detection.centre)),
        })
    }

    /// The wind at a place, as the hills make it there.
    fn wind_at(&self, t: Time, m: [f64; 2]) -> Option<Wind> {
        self.wind.wind(self.bed.hills(), t, m)
    }

    /// A circle around the next hour's danger and every threatened place.
    fn area(&self, risks: &[Risk], tally: &Tally) -> (Position, u32) {
        let grid = &self.region.grid;
        let hour = (0..grid.len())
            .filter(|c| f64::from(tally.ground[1][*c]) >= LIKELY * tally.total)
            .map(|c| (grid.middle(c), 0.0));
        let threatened = risks.iter().filter(|r| r.threatened()).filter_map(|r| {
            let p = self.region.places.iter().find(|p| p.name == r.place)?;
            Some((grid.metres(r.at), p.radius_m))
        });
        let here = (grid.metres(self.detection.centre), 500.0);
        let parts: Vec<([f64; 2], f64)> = hour.chain(threatened).chain([here]).collect();
        let (centre, radius) = circle(&parts);
        let at = grid.position(centre).unwrap_or(self.detection.centre);
        // A margin, rounded up: this is not an exact figure.
        (at, ((radius + 300.0) / 100.0).ceil() as u32 * 100)
    }

    // ---- fire ----

    /// How badly one version of the fire fits what the sensors say.
    fn fire_miss(&self, start: f64, reached: &[f32]) -> f64 {
        let (grid, now) = (&self.region.grid, self.now as f64);
        let at = |e: &Evidence| grid.cell(grid.metres(e.place)).map(|c| reached[c]);
        // A sensor that still reports clean air is hardly on burnt ground. A mild
        // mark only: a real fire leaves patches out.
        let clean = self.seen.iter().filter(|e| e.working && e.since.is_none());
        let wrong = clean.filter_map(at).filter(|t| *t < -300.0).count();
        // One that was cut off marks where the front stood at that moment.
        let late: f64 = self
            .seen
            .iter()
            .filter_map(|e| {
                let lost = e.lost? as f64 - now;
                let allowed = 360.0 + 0.3 * (lost - start).max(0.0);
                let off = (f64::from(at(e)?) - lost) / allowed;
                Some(off.clamp(-6.0, 6.0).powi(2))
            })
            .sum();
        1.5 * wrong.min(3) as f64 + late
    }

    /// What the fire's own path says about its turn from the station's wind, in
    /// degrees, and the logarithm of its pace against the rule. Each as a mean
    /// and a spread.
    fn path(&self, doubt: f64) -> [(f64, f64); 2] {
        let (mut turn, mut pace) = ((0.0, doubt), (0.0, PACE));
        let learn = |(m, s): (f64, f64), seen: f64, error: f64| {
            let gain = s * s / (s * s + error * error);
            (m + gain * (seen - m), s * (1.0 - gain).sqrt())
        };
        let mut learnt = false;
        let track = &self.detection.track;
        let all: Vec<_> = track.iter().chain(&self.detection.sighting).collect();
        for leg in all.windows(2) {
            let (a, b) = (leg[0], leg[1]);
            let (p, q) = (self.region.grid.metres(a.at), self.region.grid.metres(b.at));
            let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
            let (far, took) = (dx.hypot(dy), (b.seen - a.seen) as f64);
            let unsure = a.within_m.hypot(b.within_m) / 2.0 / far.max(1.0);
            // The mean wind along the way, as the hills make it.
            let along: Vec<[f64; 2]> = (0..8)
                .filter_map(|i| {
                    let share = (f64::from(i) + 0.5) / 8.0;
                    let t = a.seen + ((b.seen - a.seen) as f64 * share) as Time;
                    let w = self.wind_at(t, [p[0] + dx * share, p[1] + dy * share])?;
                    Some(w.vector())
                })
                .collect();
            if along.is_empty() {
                continue;
            }
            let sum = along
                .iter()
                .fold([0.0; 2], |s, w| [s[0] + w[0], s[1] + w[1]]);
            let wind = Wind::of(sum.map(|v| v / along.len() as f64));
            // Too short a way tells nothing.
            if far < 500.0 || took < 600.0 || unsure > 0.3 {
                continue;
            }
            // Conditions change from one leg to the next.
            turn.1 = f64::hypot(turn.1, 8.0);
            pace.1 = f64::hypot(pace.1, 0.15);
            // `from` turns clockwise, angles run the other way.
            let off = wind.heading() - dy.atan2(dx);
            let off = off.sin().atan2(off.cos()).to_degrees();
            // A report far to the side comes from a flank, not from the head.
            if off.abs() > 60.0 {
                continue;
            }
            turn = learn(turn, off, 10.0_f64.hypot(unsure.to_degrees()));
            let quick = (far / took / head_speed(wind)).ln();
            pace = learn(pace, quick, 0.3_f64.hypot(unsure));
            learnt = true;
        }
        // Only a fast past counts. A slow fire can run again at any moment: with
        // a limit of 0.6 the replay of 12 August 2024 missed Penteli.
        pace.0 = pace.0.clamp(0.0, 1.6_f64.ln());
        // What was learnt says how it ran until now. Ahead it may turn again.
        if learnt {
            turn.1 = f64::hypot(turn.1, TURNS);
            pace.1 = f64::hypot(pace.1, CHANGES);
        }
        [turn, pace]
    }

    fn fire(&self, rng: &mut Rng) -> Option<Tally> {
        struct Version {
            cell: usize,
            start: f64,
            weather: Vec<Spell>,
            quick: f64,
            embers: (f64, u64),
        }
        let (grid, now) = (&self.region.grid, self.now as f64);
        let sighting = self.detection.sighting;
        let alarms = self.seen.iter().filter_map(|e| e.since);
        let first = alarms.chain(sighting.map(|s| s.seen)).min()?;
        // From where the alarm is, upwind is the way back to the start.
        let wind = self.wind_at(first, grid.metres(self.detection.centre))?;
        let [doubt, strength] = self.wind.doubt(self.bed.hills(), self.now);
        let [turned, paced] = self.path(doubt);
        let alarmed: Vec<&Evidence> = self.seen.iter().filter(|e| e.since.is_some()).collect();

        // Where could it have started? Somewhere upwind of the sensors that smell
        // smoke, and not upwind of those that do not.
        let mut starts: Vec<(usize, f64, f64)> = Vec::new();
        for _ in 0..4000 {
            // A person who saw it knows the place better than any sensor.
            let (at, age) = if let Some(s) = sighting {
                let (m, off) = (grid.metres(s.at), s.within_m / 2.0);
                let at = [m[0] + off * rng.normal(), m[1] + off * rng.normal()];
                (at, (first as f64 - s.seen as f64) + rng.range(0.0, 600.0))
            } else {
                let s = grid.metres(alarmed[rng.below(alarmed.len())].place);
                let (away, age) = (rng.range(40.0, 2500.0), rng.range(120.0, 2400.0));
                let side = wind.heading() + std::f64::consts::PI + 0.35 * rng.normal();
                ([s[0] + away * side.cos(), s[1] + away * side.sin()], age)
            };
            let Some(cell) = grid.cell(at).filter(|c| self.bed.burns(*c)) else {
                continue;
            };
            let strength = rng.factor(0.7);
            let weight: f64 = self
                .seen
                .iter()
                .map(|e| {
                    // Only the first minutes tell where it began. Later alarms
                    // come from a front that has moved.
                    let early = e.since.filter(|t| *t <= first + 600);
                    let when = early.unwrap_or(self.now.min(first + 600));
                    // Smoke grows roughly with the burnt area, so with age squared.
                    let old = age + (when - first) as f64;
                    let kg_s = 0.5 * strength * (old / 900.0).powi(2);
                    let w = self.wind_at(when, grid.metres(e.place)).unwrap_or(wind);
                    let ppm = smoke_ppm(at, grid.metres(e.place), w, kg_s);
                    let p = 1.0 / (1.0 + ((e.limit / ppm.max(1e-6)).ln() / 0.6).exp());
                    if early.is_some() {
                        p.max(1e-4)
                    } else if e.working || e.since.is_some() {
                        1.0 - 0.9 * p
                    } else {
                        1.0
                    }
                })
                .product();
            starts.push((cell, first as f64 - age, weight));
        }
        let picked = resample(
            &starts.iter().map(|s| s.2).collect::<Vec<_>>(),
            FIRE_VERSIONS,
            rng,
        );

        let mut tally = Tally::new(self.region.places.len(), grid.len());
        let places: Vec<Vec<usize>> = self
            .region
            .places
            .iter()
            .map(|p| {
                // The cell size keeps the ring around a village inside the circle.
                let edge = p.radius_m + grid.cell_m()[0] * 1.5;
                let mut cells = grid.around(self.region.place_m(p), edge);
                cells.retain(|c| self.bed.burns(*c));
                cells
            })
            .collect();
        // The even wind over the map, every ten minutes until now. What comes after
        // starts from the last one.
        let oldest = starts.iter().map(|s| s.1).fold(now, f64::min);
        let slot = |t: f64| ((t.min(now) - oldest) / 600.0) as usize;
        let mut fields: Vec<Vec<[f64; 2]>> = Vec::new();
        for i in 0..=slot(now) + 1 {
            let t = (oldest + i as f64 * 600.0).min(now) as Time;
            let free = self.wind.at(self.bed.hills(), t);
            fields.push(match self.bed.hills() {
                Some(h) => (0..h.len())
                    .map(|c| between(&free, h.middle(c)).unwrap_or_default())
                    .collect(),
                // Without hills the map has one wind: the one at the alarm.
                None => {
                    let here = grid.metres(self.detection.centre);
                    vec![between(&free, here).unwrap_or_default()]
                }
            });
        }
        let field = |t: f64| if t >= now { fields.len() - 1 } else { slot(t) };
        // All random numbers first, in one order, so that a forecast can be repeated.
        let versions: Vec<Version> = picked
            .into_iter()
            .map(|i| {
                let (cell, start, _) = starts[i];
                let taught = rng.range(0.0, 1.0) >= UNTAUGHT;
                let (turned, paced) = if taught {
                    (turned, paced)
                } else {
                    ((0.0, doubt), (0.0, PACE))
                };
                let (strong, quick) = (rng.factor(strength), paced.0.exp() * rng.factor(paced.1));
                let embers = (rng.factor(1.0), rng.below(1 << 30) as u64);
                // The station may stand kilometres away, behind a ridge.
                let turn = turned.0 + turned.1 * rng.normal();
                // The wind as it was, then the last one with a drift, and every ten
                // minutes a swing of its own. Swings widen a fire.
                let drift = 6.0 * rng.normal();
                let mut weather: Vec<Spell> = Vec::new();
                let mut t = start;
                while t < now + AHEAD as f64 {
                    let ahead = (t - now).max(0.0) / 3600.0;
                    let swing = turn + drift * ahead + SWING * rng.normal();
                    // `from` grows clockwise, turns here run the other way.
                    let (s, c) = (-swing).to_radians().sin_cos();
                    weather.push(Spell {
                        t: t - now,
                        field: field(t),
                        change: [c * strong, s * strong],
                    });
                    t += 600.0;
                }
                Version {
                    cell,
                    start: start - now,
                    weather,
                    quick,
                    embers,
                }
            })
            .collect();
        let fires = in_parallel(&versions, |v| {
            let until = AHEAD as f64;
            self.bed.arrivals_in(
                v.cell, v.start, &v.weather, &fields, v.quick, until, v.embers,
            )
        });
        let misses: Vec<f64> = versions
            .iter()
            .zip(&fires)
            .map(|(v, reached)| self.fire_miss(v.start, reached))
            .collect();
        for (reached, weight) in fires.iter().zip(even_weights(&misses)) {
            tally.total += weight;
            for (cells, list) in places.iter().zip(&mut tally.places) {
                let t = cells
                    .iter()
                    .map(|c| reached[*c])
                    .fold(f32::INFINITY, f32::min);
                if t.is_finite() {
                    list.push((f64::from(t), weight));
                }
            }
            for (limit, ground) in ZONES_MIN.iter().zip(&mut tally.ground) {
                let limit = (limit * 60) as f32;
                for (g, t) in ground.iter_mut().zip(reached) {
                    if *t <= limit {
                        *g += weight as f32;
                    }
                }
            }
        }
        Some(tally)
    }

    // ---- flood ----

    fn flood(&self, rng: &mut Rng) -> Option<Tally> {
        const STEP: f64 = 120.0;
        let river = self.region.river.as_ref()?;
        let past = (MEMORY as f64 / STEP) as usize;
        let steps = past + (AHEAD as f64 / STEP) as usize;
        let time = |k: usize| {
            self.now
                .saturating_add_signed(((k as f64 - past as f64) * STEP) as i64)
        };
        let mean = |t: Time| {
            let v: Vec<f64> = self
                .rain
                .iter()
                // A gauge that fell silent says nothing about now.
                .filter(|s| s.partition_point(|r| r.0 <= t) > 0)
                .filter_map(|s| value_at(s, t))
                .collect();
            if v.is_empty() {
                0.0
            } else {
                v.iter().sum::<f64>() / v.len() as f64
            }
        };
        let seen: Vec<f64> = (0..=past).map(|k| mean(time(k))).collect();
        // Rain over the last quarter of an hour stands for the near future.
        let lately = seen[past.saturating_sub(7)..=past].iter().sum::<f64>() / 8.0;
        let levels: Vec<Option<(usize, f64)>> = self
            .region
            .places
            .iter()
            .map(|p| self.region.flood_level(p))
            .collect();

        struct Version {
            depth: Vec<Vec<f32>>,
            /// Crest at each gauge: flow in m3/s and seconds from now.
            crests: Vec<(f64, f64)>,
            miss: f64,
            /// Maps and banks are never exact: how much higher the water stands
            /// at the villages than on paper.
            local: f64,
        }
        let versions: Vec<Version> = (0..FLOOD_VERSIONS)
            .map(|_| {
                let (curve, slower) = (rng.range(62.0, 94.0), rng.factor(0.25));
                let (more, rough) = (rng.factor(0.2), rng.factor(0.15));
                // Nobody knows whether the rain will stop, go on or get worse.
                let fades = rng.range(900.0, 14_400.0);
                let turn = rng.factor(0.45);
                let rain: Vec<f64> = (0..=steps)
                    .map(|k| {
                        let ahead = |k: usize| {
                            let t = (k - past) as f64 * STEP;
                            // The change sets in over half an hour.
                            let changed = turn.powf((t / 1800.0).min(1.0));
                            lately * changed * (-t / fades).exp()
                        };
                        more * seen.get(k).copied().unwrap_or_else(|| ahead(k))
                    })
                    .collect();
                let rough = river.file.roughness.map(|n| n * rough);
                let joins: Vec<(usize, Vec<f64>)> = river
                    .file
                    .inflows
                    .iter()
                    .map(|i| {
                        let q = flood::hydrograph(i, &rain, STEP, curve, slower);
                        (river.reach_at(i.joins_m), q)
                    })
                    .collect();
                let flows = flood::route(river, &joins, STEP, rough);
                let gauges = river.file.gauges.iter();
                let crests = gauges
                    .map(|g| {
                        let q = &flows[river.reach_at(g.along_m)];
                        let top = (0..q.len()).max_by(|a, b| q[*a].total_cmp(&q[*b]));
                        let top = top.unwrap_or(0);
                        (q[top], (top as f64 - past as f64) * STEP)
                    })
                    .collect();
                let depth: Vec<Vec<f32>> = flows
                    .iter()
                    .zip(&river.reaches)
                    .map(|(q, r)| {
                        let table = DepthTable::new(r, rough, q);
                        q.iter().map(|q| table.depth(*q) as f32).collect()
                    })
                    .collect();
                // How far is this version from the levels measured lately?
                let mut miss = 0.0;
                for (g, s) in river.file.gauges.iter().zip(&self.level) {
                    let reach = &depth[river.reach_at(g.along_m)];
                    for back in 0..8 {
                        let t = self.now - 600 * back;
                        let fresh = s.iter().any(|r| r.0 <= t && r.0 + 1200 > t);
                        if let Some(v) = value_at(s, t).filter(|_| fresh) {
                            let k = past - (600 * back) as usize / STEP as usize;
                            miss += ((f64::from(reach[k]) - v) / 0.35).powi(2);
                        }
                    }
                }
                Version {
                    depth,
                    crests,
                    miss,
                    local: rng.factor(0.12),
                }
            })
            .collect();
        let weights = even_weights(&versions.iter().map(|v| v.miss).collect::<Vec<_>>());

        let mut tally = Tally::new(self.region.places.len(), self.region.grid.len());
        tally.total = weights.iter().sum();
        for (i, g) in river.file.gauges.iter().enumerate() {
            let shares = |f: &dyn Fn(&Version) -> f64| {
                let mut list: Vec<(f64, f64)> = versions
                    .iter()
                    .zip(&weights)
                    .map(|(v, w)| (f(v), *w))
                    .collect();
                list.sort_by(|a, b| a.0.total_cmp(&b.0));
                [0.1, 0.5, 0.9].map(|share| {
                    let mut sum = 0.0;
                    let at = list.iter().find(|(_, w)| {
                        sum += w / tally.total;
                        sum >= share
                    });
                    at.or(list.last()).map_or(0.0, |v| v.0)
                })
            };
            let flow = shares(&|v| v.crests[i].0);
            let at = shares(&|v| v.crests[i].1);
            tally.crests.push(Crest {
                gauge: g.sensor.clone(),
                flow,
                at: at.map(|t| self.now.saturating_add_signed(t as i64)),
            });
        }
        for (v, w) in versions.iter().zip(&weights) {
            for (level, list) in levels.iter().zip(&mut tally.places) {
                let Some((reach, over)) = level else { continue };
                // A flood that has already drained away is not a danger ahead.
                let hit = (past.saturating_sub(15)..=steps)
                    .find(|k| f64::from(v.depth[*reach][*k]) * v.local >= *over);
                if let Some(k) = hit {
                    list.push(((k as f64 - past as f64) * STEP, *w));
                }
            }
        }
        // Ground: the depth that three of ten versions reach within each limit.
        for (limit, ground) in ZONES_MIN.iter().zip(&mut tally.ground) {
            let end = past + (f64::from(*limit) * 60.0 / STEP) as usize;
            let depth: Vec<f64> = (0..river.reaches.len())
                .map(|r| {
                    let mut peaks: Vec<(f32, f64)> = versions
                        .iter()
                        .zip(&weights)
                        .map(|(v, w)| {
                            (
                                v.depth[r][past..=end].iter().copied().fold(0.0, f32::max),
                                *w,
                            )
                        })
                        .collect();
                    peaks.sort_by(|a, b| b.0.total_cmp(&a.0));
                    let mut sum = 0.0;
                    let enough = peaks.iter().find(|p| {
                        sum += p.1;
                        sum >= LIKELY * tally.total
                    });
                    enough.map_or(0.0, |p| f64::from(p.0))
                })
                .collect();
            for (g, wet) in ground.iter_mut().zip(self.region.flooded(&depth)) {
                *g = if wet { tally.total as f32 } else { 0.0 };
            }
        }
        Some(tally)
    }
}

/// Run `f` on every item, on all processor cores. A browser has only one.
fn in_parallel<A: Sync, B: Send>(items: &[A], f: impl Fn(&A) -> B + Sync) -> Vec<B> {
    let cores = if cfg!(target_family = "wasm") {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    };
    if cores == 1 || items.len() < 2 {
        return items.iter().map(f).collect();
    }
    let f = &f;
    std::thread::scope(|s| {
        let parts: Vec<_> = items
            .chunks(items.len().div_ceil(cores))
            .map(|part| s.spawn(move || part.iter().map(f).collect::<Vec<B>>()))
            .collect();
        let done = parts
            .into_iter()
            .map(|p| p.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
        done.flatten().collect()
    })
}

/// Depth for many flows in one reach, without solving Manning each time.
struct DepthTable {
    flows: Vec<f64>,
    step: f64,
}
impl DepthTable {
    fn new(r: &crate::region::Reach, rough: [f64; 2], flows: &[f64]) -> Self {
        let most = flood::depth(r, rough, flows.iter().copied().fold(0.01, f64::max));
        let step = (most / 60.0).max(0.01);
        Self {
            flows: (0..=61)
                .map(|i| flood::flow(r, rough, f64::from(i) * step))
                .collect(),
            step,
        }
    }
    fn depth(&self, q: f64) -> f64 {
        let i = self
            .flows
            .partition_point(|f| *f <= q)
            .clamp(1, self.flows.len() - 1);
        let (a, b) = (self.flows[i - 1], self.flows[i]);
        (i as f64 - 1.0 + ((q - a) / (b - a)).clamp(0.0, 1.0)) * self.step
    }
}

/// Turn misfits into weights. They are softened until at least 30 versions
/// count, because a handful would look far more certain than it is.
fn even_weights(miss: &[f64]) -> Vec<f64> {
    let best = miss.iter().copied().fold(f64::INFINITY, f64::min);
    let at = |soft: f64| -> Vec<f64> {
        miss.iter()
            .map(|m| (-0.5 * (m - best) * soft).exp())
            .collect()
    };
    let count = |w: &[f64]| {
        let sum: f64 = w.iter().sum();
        sum * sum / w.iter().map(|v| v * v).sum::<f64>()
    };
    let mut soft = 1.0;
    let mut w = at(soft);
    while count(&w) < 30.0 && soft > 1e-6 {
        soft *= 0.7;
        w = at(soft);
    }
    w
}

/// Draw `n` indexes in proportion to their weights, evenly spread.
fn resample(weights: &[f64], n: usize, rng: &mut Rng) -> Vec<usize> {
    let total: f64 = weights.iter().sum();
    if weights.is_empty() || total <= 0.0 {
        return Vec::new();
    }
    let step = total / n as f64;
    let mut want = step * rng.unit();
    let (mut sum, mut out) = (0.0, Vec::with_capacity(n));
    for (i, w) in weights.iter().enumerate() {
        sum += w;
        while want < sum && out.len() < n {
            out.push(i);
            want += step;
        }
    }
    out
}

/// A small circle that holds all given circles (Badoiu and Clarkson).
fn circle(parts: &[([f64; 2], f64)]) -> ([f64; 2], f64) {
    let far = |c: [f64; 2]| {
        parts
            .iter()
            .map(|p| (distance(c, p.0) + p.1, p.0))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or((0.0, c))
    };
    let mut c = parts.first().map_or([0.0; 2], |p| p.0);
    for i in 1..400 {
        let to = far(c).1;
        let share = 1.0 / f64::from(i + 1);
        c = [c[0] + (to[0] - c[0]) * share, c[1] + (to[1] - c[1]) * share];
    }
    (c, far(c).0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_circle_holds_everything_and_is_not_much_too_large() {
        let (c, r) = circle(&[
            ([0.0, 0.0], 0.0),
            ([1000.0, 0.0], 0.0),
            ([500.0, 300.0], 100.0),
        ]);
        assert!(
            (c[0] - 500.0).abs() < 20.0 && (500.0..520.0).contains(&r),
            "{c:?} {r}"
        );
    }
    #[test]
    fn no_handful_of_versions_decides_alone() {
        let w = even_weights(&(0..400).map(|i| f64::from(i * i)).collect::<Vec<_>>());
        let sum: f64 = w.iter().sum();
        assert!(sum * sum / w.iter().map(|v| v * v).sum::<f64>() >= 30.0);
    }
    #[test]
    fn draws_follow_the_weights() {
        let picked = resample(&[1.0, 0.0, 3.0], 400, &mut Rng::new(1));
        let n = |i| picked.iter().filter(|p| **p == i).count();
        assert!(picked.len() == 400 && n(0).abs_diff(100) <= 1 && n(1) == 0);
    }
}
