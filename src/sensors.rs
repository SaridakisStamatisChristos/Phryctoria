//! Fire, flood, ground-motion, weather and gas sensors.
//!
//! Readings arrive from a LoRaWAN server on this machine, or as plain JSON. The
//! unit turns them into detections for the operator and for 112. It never warns
//! the public by itself: a detection only suggests an alert, which people sign.

use crate::{
    alert::{Hazard, Severity},
    camera::{
        place::{apart, bearing, crossing, Fix},
        Status,
    },
    since,
    wire::{unhex, Position},
    Time,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};

/// How long an alarm counts after its last alarming reading. Shaking is over in
/// seconds, and radio sensors answer at different moments.
const HOLD: Time = 300;
/// A detection closes after this long without an active alarm.
const CLOSE: Time = 1800;
/// How long a sensor that was cut off during an alarm keeps a detection open.
const LOST: Time = 6 * 3600;
/// How long a reported fire stays open if nobody closes it.
const SIGHTED: Time = 12 * 3600;
/// Two reports this far apart, in metres for each second between them, can still
/// be the same fire.
const FASTEST: f64 = 3.0;
/// Readings that waited longer than this say nothing about the present.
const STALE: Time = 900;
const HISTORY: usize = 64;
/// Stands among the sensors of a detection for a person's report.
const REPORT: &str = "Αναφορά";
/// Two directions from one camera this close, in degrees, show one fire.
const SAME_WAY: f64 = 4.0;
/// How long a camera stays quiet about a place after an operator closed it.
const MUTED: Time = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    #[default]
    Normal,
    Watch,
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Test {
    Above,
    /// For example the distance from a bridge down to the water.
    Below,
    /// Change over the last hour, measured across at least ten minutes.
    RisePerHour,
    FallPerHour,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Name of the value in the reading. Dots reach into nested objects.
    pub field: String,
    #[serde(default)]
    pub unit: String,
    pub test: Test,
    pub watch: f64,
    pub warning: f64,
    /// Readings in a row that must agree, so one bad reading raises nothing.
    #[serde(default = "two")]
    pub readings: u8,
}
fn two() -> u8 {
    2
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sensor {
    /// The device EUI for LoRaWAN, or any 16 hex digits.
    pub id: String,
    pub name: String,
    pub hazard: Hazard,
    /// Latitude and longitude in degrees.
    pub at: [f64; 2],
    pub rules: Vec<Rule>,
    #[serde(default = "half_hour")]
    pub silent_after_min: u32,
}
fn half_hour() -> u32 {
    30
}

#[derive(Debug, thiserror::Error)]
pub enum SensorError {
    #[error("sensor {0}: {1}")]
    Config(String, &'static str),
    #[error("sensor list: {0}")]
    Json(#[from] serde_json::Error),
    #[error("not a sensor reading: {0}")]
    Reading(&'static str),
}

impl Rule {
    /// Nature alone reaches 0.2 µSv/h, and a thousandfold slip between micro and
    /// nano would either cry wolf for ever or never warn at all.
    fn is_dose_rate(&self) -> bool {
        // The sign for micro has two forms that look the same.
        let scale = match self.unit.replace('\u{3bc}', "\u{b5}").as_str() {
            "\u{b5}Sv/h" | "uSv/h" => 1.0,
            "nSv/h" => 1000.0,
            _ => return false,
        };
        self.test == Test::Above && self.watch > 0.2 * scale && self.warning <= 1000.0 * scale
    }
    /// Order values so that a larger number is always worse.
    fn sign(&self) -> f64 {
        if self.test == Test::Below {
            -1.0
        } else {
            1.0
        }
    }
    fn level(&self, v: f64) -> Level {
        let s = self.sign();
        if v * s >= self.warning * s {
            Level::Warning
        } else if v * s >= self.watch * s {
            Level::Watch
        } else {
            Level::Normal
        }
    }
}

/// How far apart two sensors of a kind can be and still see one event.
fn reach_m(h: Hazard) -> f64 {
    match h {
        Hazard::Wildfire | Hazard::Industrial | Hazard::Other => 3_000.0,
        Hazard::Flood | Hazard::Storm | Hazard::Radiation => 20_000.0,
        Hazard::Earthquake => 50_000.0,
    }
}
/// Sample radius and instruction for a suggested alert. Civil Protection must
/// approve the real ones.
fn suggestion(h: Hazard) -> (u32, u16) {
    match h {
        Hazard::Wildfire => (3_000, 101),
        Hazard::Flood => (2_000, 103),
        Hazard::Earthquake => (20_000, 104),
        Hazard::Storm => (10_000, 102),
        Hazard::Industrial => (1_500, 102),
        Hazard::Radiation => (10_000, 106),
        Hazard::Other => (1_000, 102),
    }
}

#[derive(Default)]
struct Track {
    /// What the sensor sent.
    raw: VecDeque<(Time, f64)>,
    /// The level each reading points to, newest last.
    seen: VecDeque<Level>,
    level: Level,
}

impl Track {
    fn push(&mut self, rule: &Rule, v: f64, now: Time) {
        self.raw.push_back((now, v));
        while self.raw.len() > HISTORY || self.raw.front().is_some_and(|r| since(r.0, now) > 3600) {
            self.raw.pop_front();
        }
        let judged = match rule.test {
            Test::Above | Test::Below => Some(v),
            Test::RisePerHour | Test::FallPerHour => {
                let old = self.raw.front().filter(|r| now.saturating_sub(r.0) >= 600);
                let way = if rule.test == Test::RisePerHour {
                    1.0
                } else {
                    -1.0
                };
                old.map(|(t, o)| way * (v - o) * 3600.0 / (now - t) as f64)
            }
        };
        let Some(judged) = judged else { return };
        let level = rule.level(judged);
        let n = usize::from(rule.readings.max(1));
        self.seen.push_back(level);
        while self.seen.len() > n + 1 {
            self.seen.pop_front();
        }
        // Up when the last n agree. Down when one more than that agrees.
        let last = |k: usize| self.seen.iter().rev().take(k).copied();
        if self.seen.len() >= n {
            let agreed = last(n).min().unwrap_or_default();
            if agreed > self.level {
                self.level = agreed;
            }
        }
        if self.seen.len() > n {
            let highest = last(n + 1).max().unwrap_or_default();
            if highest < self.level {
                self.level = highest;
            }
        }
    }
}

struct Station {
    cfg: Sensor,
    place: Position,
    tracks: Vec<Track>,
    heard: Option<Time>,
    battery: Option<u8>,
    /// Last reading at warning level.
    alarm: Option<Time>,
    /// First reading of the present alarm.
    since: Option<Time>,
}
impl Station {
    fn level(&self) -> Level {
        self.tracks
            .iter()
            .map(|t| t.level)
            .max()
            .unwrap_or_default()
    }
    fn alarmed(&self, now: Time) -> bool {
        // Smoke and high water last until a reading says otherwise. A jolt does not.
        let lasting = self.cfg.hazard != Hazard::Earthquake && !self.silent(now);
        (lasting && self.level() == Level::Warning) || self.alarm.is_some_and(|t| t + HOLD > now)
    }
    /// Fell silent in the middle of an alarm. That is no all-clear: the fire or
    /// the water has probably destroyed it.
    fn cut_off(&self, now: Time) -> bool {
        self.silent(now)
            && self.level() == Level::Warning
            && self.alarm.is_some_and(|t| t + LOST > now)
    }
    fn silent(&self, now: Time) -> bool {
        let limit = Time::from(self.cfg.silent_after_min) * 60;
        self.heard.is_some_and(|t| since(t, now) > limit)
    }
}

/// Where and when someone saw a fire.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Sighting {
    pub at: Position,
    pub seen: Time,
    /// How far off the place may be, in metres.
    pub within_m: f64,
}

/// Smoke or heat that a camera sees.
#[derive(Debug, Clone, Serialize)]
pub struct View {
    /// The camera's id and name.
    pub camera: String,
    pub name: String,
    pub from: Position,
    /// Compass direction in degrees.
    pub bearing: f64,
    /// Where the line of sight meets the ground, if the map shows it.
    #[serde(skip)]
    pub fix: Option<Fix>,
}

/// Sensors, cameras or a person that point to one event.
#[derive(Debug, Clone, Serialize)]
pub struct Detection {
    pub id: u64,
    pub hazard: Hazard,
    pub since: Time,
    /// Names of the sensors that raised an alarm.
    pub sensors: Vec<String>,
    /// At least two sensors agree.
    pub confirmed: bool,
    pub centre: Position,
    pub radius_m: u32,
    pub severity: Severity,
    pub code: u16,
    /// Set if a person reported it. It stays open until an operator closes it.
    pub sighting: Option<Sighting>,
    /// Where people saw the same fire before, oldest first. Its path tells the
    /// forecast how this fire really moves.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub track: Vec<Sighting>,
    /// What cameras see of it. With no `sighting`, only the direction is known, and
    /// `centre` is where the camera stands.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<View>,
    /// A person gave the place. A camera never moves it: it sees the smoke, they
    /// see the fire.
    #[serde(skip)]
    reported: bool,
    #[serde(skip)]
    members: Vec<usize>,
    #[serde(skip)]
    last: Time,
}

/// What one sensor says about an event, for the forecast.
#[derive(Debug, Clone)]
pub struct Evidence {
    pub hazard: Hazard,
    pub place: Position,
    /// Start of its alarm, if it raised one.
    pub since: Option<Time>,
    /// The strictest limit in its rules.
    pub limit: f64,
    /// Heard lately, so its silence about an event means something.
    pub working: bool,
    /// It raised an alarm and then fell silent at this time: probably destroyed.
    pub lost: Option<Time>,
}

#[derive(Default)]
pub struct Sensors {
    list: Vec<Station>,
    open: Vec<Detection>,
    next: u64,
    /// Directions that an operator has closed: camera, direction, and when.
    muted: Vec<(String, f64, Time)>,
    pub cameras: Vec<Status>,
    /// Readings from devices that are not on the list.
    pub unknown: u32,
}

/// One reading, whatever it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub id: String,
    pub values: Value,
    pub battery: Option<u8>,
    pub at: Option<Time>,
}

impl Reading {
    /// Accepts a ChirpStack v4 event, or `{"id": …, "values": {…}, "battery": …}`.
    /// None means an event that carries no measurement, such as a join.
    pub fn parse(event: Option<&str>, body: &Value) -> Result<Option<Self>, SensorError> {
        let pct = |v: &Value| {
            v.as_f64()
                .filter(|b| (0.0..=100.0).contains(b))
                .map(|b| b.round() as u8)
        };
        if let Some(id) = body["deviceInfo"]["devEui"].as_str() {
            let at = body["time"].as_str().and_then(when);
            let r = |values, battery| {
                Ok(Some(Self {
                    id: id.to_ascii_lowercase(),
                    values,
                    battery,
                    at,
                }))
            };
            return match event {
                Some("up") | None if body["object"].is_object() => {
                    r(body["object"].clone(), pct(&body["object"]["battery"]))
                }
                Some("up") => Err(SensorError::Reading(
                    "no decoded values; set a codec in the device profile",
                )),
                Some("status") => {
                    // On mains power or with no reading, the level field means nothing.
                    let none = body["batteryLevelUnavailable"] == true
                        || body["externalPowerSource"] == true;
                    r(Value::Null, pct(&body["batteryLevel"]).filter(|_| !none))
                }
                _ => Ok(None),
            };
        }
        let id = body["id"].as_str().ok_or(SensorError::Reading("no id"))?;
        if !body["values"].is_object() {
            return Err(SensorError::Reading("no values"));
        }
        Ok(Some(Self {
            id: id.to_ascii_lowercase(),
            values: body["values"].clone(),
            battery: pct(&body["battery"]),
            at: body["time"].as_u64(),
        }))
    }
    /// Recent enough to say something about the present.
    pub(crate) fn is_fresh(&self, now: Time) -> bool {
        self.at.is_none_or(|t| t.saturating_add(STALE) >= now)
    }
    pub(crate) fn number(&self, field: &str) -> Option<f64> {
        let v = field.split('.').try_fold(&self.values, |v, k| v.get(k))?;
        let n = v
            .as_f64()
            .or_else(|| v.as_bool().map(|b| f64::from(u8::from(b))));
        n.filter(|n| n.is_finite())
    }
}
fn when(s: &str) -> Option<Time> {
    let t = time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()?;
    u64::try_from(t.unix_timestamp()).ok()
}

impl Sensors {
    pub fn load(json: &str) -> Result<Self, SensorError> {
        let list: Vec<Sensor> = serde_json::from_str(json)?;
        let mut out = Self::default();
        for mut s in list {
            let bad = |why| Err(SensorError::Config(s.name.clone(), why));
            s.id = s.id.to_ascii_lowercase();
            if unhex(&s.id).is_none_or(|b| b.len() != 8) {
                return bad("the id must be 16 hex digits");
            }
            if out.list.iter().any(|o: &Station| o.cfg.id == s.id) {
                return bad("the id is listed twice");
            }
            let Some(place) = Position::from_degrees(s.at[0], s.at[1]) else {
                return bad("the position is not a place");
            };
            if s.rules.is_empty() {
                return bad("it has no rules");
            }
            for r in &s.rules {
                let sign = r.sign();
                if !(r.watch.is_finite() && r.warning.is_finite())
                    || r.warning * sign < r.watch * sign
                {
                    return bad("the warning limit must be worse than the watch limit");
                }
            }
            if s.hazard == Hazard::Radiation && !s.rules.iter().all(Rule::is_dose_rate) {
                return bad("radiation limits need the unit µSv/h or nSv/h, above 0.2 µSv/h");
            }
            let tracks = s.rules.iter().map(|_| Track::default()).collect();
            out.list.push(Station {
                cfg: s,
                place,
                tracks,
                heard: None,
                battery: None,
                alarm: None,
                since: None,
            });
        }
        Ok(out)
    }
    pub fn len(&self) -> usize {
        self.list.len()
    }
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Take in a reading. Returns a detection when one is new or has just been
    /// confirmed by another sensor.
    pub fn feed(&mut self, r: &Reading, now: Time) -> Option<Detection> {
        let Some(i) = self.list.iter().position(|s| s.cfg.id == r.id) else {
            self.unknown = self.unknown.saturating_add(1);
            return None;
        };
        let s = &mut self.list[i];
        s.battery = r.battery.or(s.battery);
        if !r.is_fresh(now) {
            return None;
        }
        s.heard = Some(now);
        for (rule, track) in s.cfg.rules.iter().zip(&mut s.tracks) {
            if let Some(v) = r.number(&rule.field) {
                track.push(rule, v, now);
            }
        }
        if s.level() != Level::Warning {
            return None;
        }
        // Smoke comes and goes with the wind, so a short pause is no new alarm.
        if s.alarm.is_none_or(|t| since(t, now) > CLOSE) {
            s.since = Some(now);
        }
        s.alarm = Some(now);
        self.detect(i, now)
    }

    fn detect(&mut self, i: usize, now: Time) -> Option<Detection> {
        self.expire(now);
        let (hazard, place) = (self.list[i].cfg.hazard, self.list[i].place);
        let near =
            |s: &Station| s.cfg.hazard == hazard && s.place.distance_m(place) <= reach_m(hazard);
        let known = self.open.iter().position(|d| {
            d.hazard == hazard
                && (d.members.contains(&i)
                    || d.members.iter().any(|m| near(&self.list[*m]))
                    || d.sighting
                        .is_some_and(|s| s.at.distance_m(place) <= reach_m(hazard))
                    || d.looks_at(place))
        });
        let at = known.unwrap_or_else(|| {
            self.next += 1;
            let (radius_m, code) = suggestion(hazard);
            self.open.push(Detection {
                id: self.next,
                hazard,
                since: now,
                sensors: Vec::new(),
                confirmed: false,
                centre: place,
                radius_m,
                severity: Severity::Severe,
                code,
                sighting: None,
                track: Vec::new(),
                views: Vec::new(),
                reported: false,
                members: Vec::new(),
                last: now,
            });
            self.open.len() - 1
        });
        let d = &mut self.open[at];
        d.last = now;
        // The same sensor again adds nothing, however often it repeats.
        if !d.members.contains(&i) {
            d.members.push(i);
            d.sensors.push(self.list[i].cfg.name.clone());
            let n = d.members.len() as i64;
            let mean = |f: fn(&Position) -> i32| {
                let sum: i64 = d
                    .members
                    .iter()
                    .map(|m| i64::from(f(&self.list[*m].place)))
                    .sum();
                (sum / n) as i32
            };
            // A sighting says more about the place than a sensor downwind of it.
            d.centre = d.sighting.map_or(
                Position {
                    lat_e6: mean(|p| p.lat_e6),
                    lon_e6: mean(|p| p.lon_e6),
                },
                |s| s.at,
            );
            let far = d
                .members
                .iter()
                .map(|m| self.list[*m].place.distance_m(d.centre))
                .fold(0.0, f64::max);
            // Rounded up to whole hundreds of metres: this is not an exact figure.
            d.radius_m = ((far + f64::from(suggestion(hazard).0)) / 100.0).ceil() as u32 * 100;
        }
        let agreeing = d
            .members
            .iter()
            .filter(|m| self.list[**m].alarmed(now))
            .count();
        // A person or a camera and a sensor confirm each other, like two sensors.
        let needed = if d.sighting.is_some() || !d.views.is_empty() {
            1
        } else {
            2
        };
        let newly = agreeing >= needed && !d.confirmed;
        if newly {
            (d.confirmed, d.severity) = (true, Severity::Extreme);
        }
        (known.is_none() || newly).then(|| d.clone())
    }

    /// Open a detection for a fire that a person reported.
    pub fn report_fire(&mut self, s: Sighting, now: Time) -> Detection {
        self.expire(now);
        // A camera may have seen it first. Then the two confirm each other.
        let seen = self.open.iter_mut().find(|d| {
            let same = |p: Sighting| {
                let moved = FASTEST * p.seen.abs_diff(s.seen) as f64;
                p.at.distance_m(s.at) <= moved.min(3_000.0) + p.within_m + s.within_m
            };
            !d.views.is_empty() && !d.reported && (d.sighting.is_some_and(same) || d.looks_at(s.at))
        });
        if let Some(d) = seen {
            d.since = d.since.min(s.seen);
            (d.reported, d.last, d.centre) = (true, now, s.at);
            (d.confirmed, d.severity) = (true, Severity::Extreme);
            d.sighting = Some(s);
            d.sensors.push(REPORT.into());
            return d.clone();
        }
        self.next += 1;
        let (radius_m, code) = suggestion(Hazard::Wildfire);
        // Is it an earlier fire that has moved here? The earlier report stays
        // open all the same, as it may still burn there, or be another fire.
        let before = self.open.iter().filter_map(|d| {
            let p = d.sighting.filter(|p| p.seen < s.seen)?;
            let reach = FASTEST * (s.seen - p.seen) as f64 + p.within_m + s.within_m;
            (p.at.distance_m(s.at) <= reach).then_some((p, d))
        });
        let track = before
            .max_by_key(|(p, _)| p.seen)
            .map_or(Vec::new(), |(p, d)| {
                let mut all = d.track.clone();
                all.push(p);
                all
            });
        let d = Detection {
            id: self.next,
            hazard: Hazard::Wildfire,
            since: s.seen.min(now),
            sensors: vec![REPORT.into()],
            confirmed: false,
            centre: s.at,
            radius_m,
            severity: Severity::Severe,
            code,
            sighting: Some(s),
            track,
            views: Vec::new(),
            reported: true,
            members: Vec::new(),
            last: now,
        };
        self.open.push(d.clone());
        d
    }
    /// Close a reported fire. False if there is none with this number.
    pub fn close(&mut self, id: u64, now: Time) -> bool {
        let given = |d: &Detection| d.sighting.is_some() || !d.views.is_empty();
        let Some(i) = self.open.iter().position(|d| d.id == id && given(d)) else {
            return false;
        };
        for v in self.open.remove(i).views {
            self.muted.push((v.camera, v.bearing, now));
        }
        true
    }

    /// A camera sees smoke or heat, and has seen it for a while. Returns a
    /// detection when one is new, has just been confirmed, or has found its place.
    pub fn see(&mut self, v: View, now: Time) -> Option<Detection> {
        self.expire(now);
        self.muted.retain(|(.., t)| since(*t, now) < MUTED);
        let same = |camera: &str, way: f64| camera == v.camera && apart(way, v.bearing) <= SAME_WAY;
        if self.muted.iter().any(|(c, way, _)| same(c, *way)) {
            return None;
        }
        let list = &self.list;
        let fits = |d: &Detection| -> bool {
            if d.hazard != Hazard::Wildfire {
                return false;
            }
            if d.views.iter().any(|o| o.camera == v.camera) {
                return d.views.iter().any(|o| same(&o.camera, o.bearing));
            }
            if let Some(s) = d.sighting {
                // Either the places agree, or the camera looks that way.
                return v.fix.map_or(points(&v, s.at, s.within_m), |f| {
                    f.at.distance_m(s.at) <= f.within_m + s.within_m + 1_000.0
                });
            }
            if let Some(o) = d.views.first() {
                return crossing((o.from, o.bearing), (v.from, v.bearing)).is_some();
            }
            let close = |m: &usize| match v.fix {
                Some(f) => {
                    f.at.distance_m(list[*m].place) <= reach_m(Hazard::Wildfire) + f.within_m
                }
                None => points(&v, list[*m].place, 500.0),
            };
            d.members.iter().any(close)
        };
        let known = self.open.iter().position(fits);
        let at = known.unwrap_or_else(|| {
            self.next += 1;
            let (radius_m, code) = suggestion(Hazard::Wildfire);
            self.open.push(Detection {
                id: self.next,
                hazard: Hazard::Wildfire,
                since: now,
                sensors: Vec::new(),
                confirmed: false,
                centre: v.from,
                radius_m,
                severity: Severity::Severe,
                code,
                sighting: None,
                track: Vec::new(),
                views: Vec::new(),
                reported: false,
                members: Vec::new(),
                last: now,
            });
            self.open.len() - 1
        });
        let d = &mut self.open[at];
        d.last = now;
        if d.views.iter().any(|o| o.camera == v.camera) {
            return None;
        }
        // The best of: this camera on the map, and where two cameras' views cross.
        let crossed = d
            .views
            .iter()
            .filter_map(|o| crossing((o.from, o.bearing), (v.from, v.bearing)));
        let better = crossed
            .chain(v.fix)
            .min_by(|a, b| a.within_m.total_cmp(&b.within_m))
            .filter(|f| d.sighting.is_none_or(|s| f.within_m < s.within_m));
        let placed = d.sighting.is_none() && better.is_some();
        if let Some(f) = better.filter(|_| !d.reported) {
            d.centre = f.at;
            d.sighting = Some(Sighting {
                at: f.at,
                seen: d.since,
                within_m: f.within_m,
            });
        }
        let alone = d.sensors.is_empty();
        d.sensors.push(v.name.clone());
        d.views.push(v);
        let newly = !alone && !d.confirmed;
        if newly {
            (d.confirmed, d.severity) = (true, Severity::Extreme);
        }
        (known.is_none() || newly || placed).then(|| d.clone())
    }

    fn expire(&mut self, now: Time) {
        let list = &self.list;
        self.open.retain(|d| {
            let holds = |m: &usize| list[*m].alarmed(now) || list[*m].cut_off(now);
            let held = (d.sighting.is_some() || !d.views.is_empty()) && d.last + SIGHTED > now;
            held || d.last + CLOSE > now || d.members.iter().any(holds)
        });
    }

    pub fn detections(&self) -> &[Detection] {
        &self.open
    }
    pub fn evidence(&self, now: Time) -> Vec<Evidence> {
        let one = |s: &Station| Evidence {
            hazard: s.cfg.hazard,
            place: s.place,
            since: s
                .since
                .filter(|_| s.alarm.is_some_and(|t| t + 3 * 3600 > now)),
            limit: s
                .cfg
                .rules
                .iter()
                .map(|r| r.warning)
                .fold(f64::MAX, f64::min),
            working: s.heard.is_some() && !s.silent(now),
            lost: s.heard.filter(|_| s.cut_off(now)),
        };
        self.list.iter().map(one).collect()
    }

    /// What the console shows.
    pub fn view(&mut self, now: Time) -> Value {
        self.expire(now);
        let row = |s: &Station| {
            let values: BTreeMap<&str, Value> = s
                .cfg
                .rules
                .iter()
                .zip(&s.tracks)
                .filter_map(|(r, t)| {
                    let v = t.raw.back()?.1;
                    Some((
                        r.field.as_str(),
                        serde_json::json!({ "value": v, "unit": r.unit }),
                    ))
                })
                .collect();
            serde_json::json!({ "id": s.cfg.id, "name": s.cfg.name, "hazard": s.cfg.hazard, "level": s.level(),
                "position": s.place, "heard": s.heard, "silent": s.silent(now), "battery": s.battery, "values": values })
        };
        serde_json::json!({ "list": self.list.iter().map(row).collect::<Vec<_>>(), "detections": self.open,
            "cameras": self.cameras, "unknown": self.unknown })
    }
}

/// A line of sight passes this place, near enough to be seen.
fn points(v: &View, at: Position, within_m: f64) -> bool {
    let d = v.from.distance_m(at);
    let slack = (within_m / d.max(1.0)).atan().to_degrees() + 1.0;
    d <= 40_000.0 && apart(bearing(v.from, at), v.bearing) <= slack
}

impl Detection {
    fn looks_at(&self, place: Position) -> bool {
        self.sighting.is_none() && self.views.iter().any(|v| points(v, place, 500.0))
    }
    /// The place, unless a camera knows only the direction.
    pub fn place(&self) -> Option<Position> {
        let nowhere = self.sighting.is_none() && self.members.is_empty();
        (!nowhere).then_some(self.centre)
    }
    /// A line for the 112 desk, in Greek, that fits a report's 80 characters.
    pub fn line(&self) -> String {
        let what = match self.hazard {
            Hazard::Wildfire => "Φωτιά",
            Hazard::Earthquake => "Σεισμός",
            Hazard::Flood => "Πλημμύρα",
            Hazard::Storm => "Καταιγίδα",
            Hazard::Industrial => "Αέρια",
            Hazard::Radiation => "Ραδιενέργεια",
            Hazard::Other => "Κίνδυνος",
        };
        let way = match (self.place(), self.views.first()) {
            (None, Some(v)) => format!(" {:.0}°", v.bearing),
            _ => String::new(),
        };
        format!("{what}{way}: {}", self.sensors.join(", "))
    }
}
