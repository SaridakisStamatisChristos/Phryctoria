//! A drill: an invented fire or flood, two real units and a real 112 desk.
//!
//! Only the event and the radio waves are made up. Sensor readings, detections,
//! forecasts, encryption, mesh frames, signatures, receipts and warnings all run
//! through the code that runs in the field.

pub mod ground;
pub mod truth;

use crate::random::{rng, Rng as _};
use crate::{
    alert::{self, Alert, Kind, Severity},
    centre::Centre,
    error::ApiError,
    forecast::{Forecast, Forecaster},
    keys::{Keyring, Role},
    links::Link,
    node::{Config, Identity, Node, NodeError},
    region::distance,
    rng::Rng,
    sensors::{Reading, Sensors},
    store::Store,
    view,
    wire::Position,
    Time,
};
use ed25519_dalek::SigningKey;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;
pub use truth::{Scenario, Truth};
use x25519_dalek::{PublicKey, StaticSecret};

/// Assumed reach of a unit's cell.
pub const CELL_M: f64 = 5_000.0;
/// Share of mesh frames the drill loses on purpose.
const LOSS: f64 = 0.1;

#[derive(Debug, thiserror::Error)]
pub enum DrillError {
    #[error(transparent)]
    Region(#[from] crate::region::RegionError),
    #[error(transparent)]
    Sensors(#[from] crate::sensors::SensorError),
    #[error(transparent)]
    Store(#[from] crate::store::StoreError),
    #[error(transparent)]
    Node(#[from] NodeError),
    #[error("{0}")]
    Other(&'static str),
}
impl From<ApiError> for DrillError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::Internal(_) => Self::Other("the 112 desk could not save a report"),
            _ => Self::Other("the 112 desk refused a report"),
        }
    }
}
type Result<T> = std::result::Result<T, DrillError>;

/// Something worth telling, in the order it happened.
#[derive(Debug, Clone, Serialize)]
pub struct Event {
    /// Seconds since the drill began.
    pub at: u64,
    pub what: What,
}
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum What {
    Started,
    Detected {
        sensor: String,
    },
    Confirmed {
        sensors: usize,
    },
    /// The unit worked out that a place is threatened.
    Forecast {
        place: String,
        chance: u8,
        soonest: u64,
        likely: Option<u64>,
    },
    /// A report reached 112, which signed a receipt.
    AtCentre {
        text: String,
    },
    Signed {
        officer: usize,
    },
    OnAir {
        unit: usize,
        places: Vec<String>,
    },
    Reached {
        place: String,
        warned_before: Option<u64>,
    },
}

/// How a place fares.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Fate {
    pub warned: Option<u64>,
    pub reached: Option<u64>,
}

struct Draft {
    alert: Alert,
    signed: [bool; 2],
}

pub struct World {
    pub truth: Truth,
    /// The first unit has the satellite link, the second stands in the hills and
    /// hears the sensors.
    pub units: [Node; 2],
    pub centre: Centre,
    pub events: Vec<Event>,
    pub fates: Vec<Fate>,
    /// The satellite link of the first unit.
    pub satellite: bool,
    /// Forecasts run by themselves. Switch off to ask for them one by one.
    pub forecasts: bool,
    officers: [SigningKey; 2],
    draft: Option<Draft>,
    /// The last alert that went on air.
    sent: Option<Alert>,
    begun: Time,
    receipts: i64,
    rng: Rng,
}

impl World {
    pub fn new(scenario: Scenario, seed: u64, begun: Time) -> Result<Self> {
        let region = Arc::new(ground::region()?);
        let forecaster = Forecaster::new(region.clone());
        let truth = Truth::new(region.clone(), forecaster.bed().clone(), scenario, seed)
            .ok_or(DrillError::Other("the region has no river"))?;
        let mut ring = Keyring::default();
        let mut key = |role, holder: &str| {
            let k = SigningKey::generate(&mut rng());
            ring.trust(k.verifying_key(), role, holder);
            k
        };
        let officers = [
            key(Role::Field, "Αξιωματικός Α"),
            key(Role::Field, "Αξιωματικός Β"),
        ];
        let unit_keys = [key(Role::Unit, "Μονάδα 1"), key(Role::Unit, "Μονάδα 2")];
        let sign = key(Role::Centre, "112");
        let open = StaticSecret::random_from_rng(&mut rng());
        let public = PublicKey::from(&open);
        let centre = Centre::new(Store::in_memory()?, ring.clone(), sign, open)
            .ok_or(DrillError::Other("the centre's key is missing"))?;
        let mut units = Vec::new();
        for (i, (key, km)) in unit_keys
            .into_iter()
            .zip([[4.75, 1.5], [4.7, 3.6]])
            .enumerate()
        {
            let [w, h] = region.grid.cell_m();
            let at = [km[0] * 20.0 * w, km[1] * 20.0 * h];
            let cfg = Config {
                name: format!("Μονάδα {}", i + 1),
                position: region.grid.position(at),
                ..Config::default()
            };
            let id = Identity {
                key,
                centre: public,
            };
            let mut n = Node::new(cfg, Store::in_memory()?, ring.clone(), id)?;
            n.training = true;
            n.links.force(Link::Mesh, Some(true));
            units.push(n);
        }
        let units: [Node; 2] = units
            .try_into()
            .map_err(|_| DrillError::Other("two units are needed"))?;
        let places = region.places.len();
        let mut world = Self {
            truth,
            units,
            centre,
            events: Vec::new(),
            fates: vec![Fate::default(); places],
            satellite: true,
            forecasts: true,
            officers,
            draft: None,
            sent: None,
            begun,
            receipts: 0,
            rng: Rng::new(seed ^ 0xD51),
        };
        world.units[1].sensors = Sensors::load(&ground::sensors().to_string())?;
        world.units[1].forecaster = Some(forecaster);
        world.set_satellite(true);
        world.tell(What::Started);
        Ok(world)
    }

    pub fn now(&self) -> Time {
        self.begun + self.truth.at
    }
    fn tell(&mut self, what: What) {
        self.events.push(Event {
            at: self.truth.at,
            what,
        });
    }
    pub fn set_satellite(&mut self, up: bool) {
        self.satellite = up;
        self.units[0]
            .links
            .force(Link::SatelliteBroadband, Some(up));
    }

    /// Run on for `seconds`.
    pub fn run(&mut self, seconds: u64) -> Result<()> {
        for _ in 0..seconds.div_ceil(Truth::STEP) {
            self.truth.step();
            for body in self.truth.readings() {
                self.take_reading(&body)?;
            }
            // The units work once a second in the field and every step here, each
            // time catching up on the radio.
            self.radio()?;
            self.satellite_link()?;
            if self.forecasts {
                self.forecast()?;
            }
            self.watch_places();
        }
        Ok(())
    }

    fn take_reading(&mut self, body: &Value) -> Result<()> {
        let now = self.now();
        let Some(r) = Reading::parse(Some("up"), body)? else {
            return Ok(());
        };
        if let Some(d) = self.units[1].feed_sensor(&r, now)? {
            self.tell(if d.confirmed {
                What::Confirmed {
                    sensors: d.sensors.len(),
                }
            } else {
                What::Detected {
                    sensor: d.sensors.first().cloned().unwrap_or_default(),
                }
            });
        }
        Ok(())
    }

    fn radio(&mut self) -> Result<()> {
        let now = self.now();
        for n in &mut self.units {
            n.tick(now)?;
        }
        for from in 0..2 {
            for _ in 0..8 {
                let Some(frame) = self.units[from].next_frame(now) else {
                    break;
                };
                if self.rng.unit() >= LOSS {
                    self.units[1 - from].on_frame(&frame, now)?;
                }
            }
        }
        Ok(())
    }

    fn satellite_link(&mut self) -> Result<()> {
        let now = self.now();
        while let Some(u) = self.units[0].next_upload(now)? {
            let receipt = self.centre.receive(&u.body, now)?;
            self.units[0].uploaded(&u, Some(receipt), now)?;
        }
        if self.satellite {
            let (next, list) = self.centre.store().receipts_since(self.receipts, 50)?;
            for r in &list {
                self.units[0].accept_receipt(r, now)?;
            }
            if next > self.receipts {
                self.receipts = next;
                let told = self
                    .events
                    .iter()
                    .filter(|e| matches!(e.what, What::AtCentre { .. }));
                let told = told.count();
                let mut all = self.centre.store().reports(500)?;
                all.sort_by_key(|r| r.received);
                let fresh: Vec<String> =
                    all.into_iter().skip(told).map(|r| r.report.text).collect();
                for text in fresh {
                    self.tell(What::AtCentre { text });
                }
            }
        }
        Ok(())
    }

    /// Compute the forecast that is due, if any.
    pub fn forecast(&mut self) -> Result<()> {
        let now = self.now();
        let Some(job) = self.units[1].next_forecast(now) else {
            return Ok(());
        };
        let Some(f) = job.run() else { return Ok(()) };
        for r in self.units[1].accept_forecast(f, now)? {
            let since = |t: Time| t.saturating_sub(self.begun);
            self.tell(What::Forecast {
                place: r.place,
                chance: r.chance,
                soonest: since(r.soonest),
                likely: r.likely.map(since),
            });
        }
        Ok(())
    }

    fn watch_places(&mut self) {
        let at = self.truth.at;
        for i in 0..self.fates.len() {
            if self.fates[i].reached.is_none() && self.truth.reached(i) {
                self.fates[i].reached = Some(at);
                let warned_before = self.fates[i].warned.map(|w| at - w);
                let place = self.truth.region.places[i].name.clone();
                self.tell(What::Reached {
                    place,
                    warned_before,
                });
            }
        }
        for unit in 0..2 {
            if self.units[unit].on_air().is_empty() {
                continue;
            }
            let Some(here) = self.units[unit].cfg.position else {
                continue;
            };
            let region = &self.truth.region;
            let fresh: Vec<usize> = (0..self.fates.len())
                .filter(|i| {
                    let p = region.place_m(&region.places[*i]);
                    self.fates[*i].warned.is_none()
                        && distance(p, region.grid.metres(here)) <= CELL_M
                })
                .collect();
            if fresh.is_empty() {
                continue;
            }
            let places = fresh
                .iter()
                .map(|i| region.places[*i].name.clone())
                .collect();
            fresh.iter().for_each(|i| self.fates[*i].warned = Some(at));
            self.tell(What::OnAir { unit, places });
        }
    }

    // ---- officers ----

    /// The newest forecast in the hills' unit.
    pub fn outlook(&self) -> Option<&Forecast> {
        let all = self.units[1].forecaster.as_ref()?.all();
        all.into_iter().max_by_key(|f| f.made)
    }

    /// The alert the unit suggests now, if the public should hear something new.
    fn suggestion(&self) -> Option<Alert> {
        let sensors = self.units[1].sensors.detections();
        let f = self.outlook();
        let d = match f {
            Some(f) => sensors.iter().find(|d| d.id == f.detection)?,
            None => sensors.first()?,
        };
        let (centre, radius_m) = f.map_or((d.centre, d.radius_m), |f| (f.centre, f.radius_m));
        let threatened: Vec<&crate::forecast::Risk> = f
            .map(|f| f.risks.iter().filter(|r| r.threatened()).collect())
            .unwrap_or_default();
        let (kind, refs) = match &self.sent {
            None => (Kind::New, 0),
            Some(old) => {
                let inside = |p: Position| old.centre.distance_m(p) <= f64::from(old.radius_m);
                if threatened.iter().all(|r| inside(r.at)) {
                    return None;
                }
                (Kind::Update, old.id)
            }
        };
        let names: Vec<&str> = threatened.iter().map(|r| r.place.as_str()).collect();
        let text = if names.is_empty() {
            String::new()
        } else {
            format!("Κινδυνεύουν / In danger: {}.", names.join(", "))
        };
        let now = self.now();
        Some(Alert {
            id: rng().next_u64().max(1),
            kind,
            refs,
            hazard: d.hazard,
            severity: if d.confirmed {
                Severity::Extreme
            } else {
                d.severity
            },
            centre,
            radius_m,
            starts: now,
            expires: now + 6 * 3600,
            code: d.code,
            text: crate::wire::clip(&text, alert::MAX_TEXT).to_owned(),
        })
    }

    /// One officer signs. The first signature fixes the text, so both sign the
    /// same alert. The second puts it on air.
    pub fn sign(&mut self, officer: usize) -> Result<bool> {
        if officer > 1 {
            return Err(DrillError::Other("there are two officers"));
        }
        if self.draft.is_none() {
            let alert = self
                .suggestion()
                .ok_or(DrillError::Other("there is nothing to sign"))?;
            self.draft = Some(Draft {
                alert,
                signed: [false; 2],
            });
        }
        let Some(draft) = &mut self.draft else {
            return Ok(false);
        };
        if draft.signed[officer] {
            return Ok(false);
        }
        draft.signed[officer] = true;
        let ready = draft.signed == [true; 2];
        self.tell(What::Signed { officer });
        if !ready {
            return Ok(false);
        }
        let Some(draft) = self.draft.take() else {
            return Ok(false);
        };
        let keys = [&self.officers[0], &self.officers[1]];
        let signed = alert::sign(&draft.alert, &keys).map_err(NodeError::from)?;
        let now = self.now();
        self.units[1].accept_alert(&signed, now)?;
        self.sent = Some(draft.alert);
        self.watch_places();
        Ok(true)
    }

    /// Everything a screen needs.
    pub fn view(&mut self) -> Result<Value> {
        let now = self.now();
        let units = [
            view::unit(&mut self.units[0], "", now)?,
            view::unit(&mut self.units[1], "", now)?,
        ];
        let (alert, signed) = match &self.draft {
            Some(d) => (Some(d.alert.clone()), d.signed),
            None => (self.suggestion(), [false; 2]),
        };
        let chances = self.truth.region.places.iter().zip(&self.fates);
        let places: Vec<Value> = chances
            .map(|(p, f)| json!({ "name": p.name, "at": p.at, "people": p.people, "radius_m": p.radius_m, "fate": f }))
            .collect();
        Ok(json!({
            "at": self.truth.at, "scenario": self.truth.scenario, "wind": self.truth.wind_now(),
            "rain": self.truth.rain_now(), "units": units, "desk": view::desk(&self.centre, "112", now)?,
            "events": self.events, "places": places, "satellite": self.satellite,
            "draft": alert.map(|a| json!({ "alert": a, "signed": signed })), "sent": self.sent,
        }))
    }
}
