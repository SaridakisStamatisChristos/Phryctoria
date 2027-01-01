//! What "really" happens in a drill, and what the sensors measure of it.

use super::ground::{self, GAUGES, RAIN, WEATHER};
use crate::{
    fire::{Blaze, FuelBed, Wind},
    flood::Torrent,
    region::{Fuel, Region},
    rng::Rng,
};
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scenario {
    Wildfire,
    Flood,
}

pub struct Truth {
    pub region: Arc<Region>,
    pub bed: Arc<FuelBed>,
    pub scenario: Scenario,
    /// Seconds since the drill began.
    pub at: u64,
    /// Set by whoever runs the drill.
    pub wind: Wind,
    /// Heaviest rain in mm/h.
    pub rain: f64,
    pub fire: Blaze,
    pub river: Torrent,
    sway: [f64; 2],
    wetness: Vec<f64>,
    uneven: Vec<f64>,
    rng: Rng,
}

impl Truth {
    pub const STEP: u64 = 5;
    /// Where and when the drill's fire starts unless told otherwise.
    pub const START_M: [f64; 2] = [4150.0, 6650.0];
    pub const START_AT: u64 = 300;

    pub fn new(
        region: Arc<Region>,
        bed: Arc<FuelBed>,
        scenario: Scenario,
        seed: u64,
    ) -> Option<Self> {
        let mut rng = Rng::new(seed);
        let river = region.river.as_ref()?;
        let n = river.file.inflows.len();
        Some(Self {
            fire: Blaze::new(region.grid.len()),
            river: Torrent::new(river),
            scenario,
            at: 0,
            wind: match scenario {
                Scenario::Wildfire => Wind {
                    speed: 11.0,
                    from: 10.0,
                },
                Scenario::Flood => Wind {
                    speed: 6.0,
                    from: 160.0,
                },
            },
            rain: match scenario {
                Scenario::Wildfire => 0.0,
                Scenario::Flood => 92.0,
            },
            sway: [0.0; 2],
            wetness: (0..n).map(|_| rng.range(74.0, 84.0)).collect(),
            uneven: (0..n).map(|_| rng.factor(0.15)).collect(),
            rng,
            region,
            bed,
        })
    }

    pub fn ignite(&mut self, at: [f64; 2], when: u64) -> bool {
        let cell = self.region.grid.cell(at).filter(|c| self.bed.burns(*c));
        cell.inspect(|c| self.fire.ignite(*c, when as f64))
            .is_some()
    }
    /// The wind right now: what was set, swaying slowly.
    pub fn wind_now(&self) -> Wind {
        Wind {
            speed: self.wind.speed * self.sway[0].exp(),
            from: (self.wind.from + self.sway[1]).rem_euclid(360.0),
        }
    }
    /// The same at a place, as the hills make it there.
    pub fn wind_at(&self, m: [f64; 2]) -> Wind {
        let even = self.wind_now();
        let hills = self.bed.hills();
        let here = hills.and_then(|h| Some(h.apply(h.column(m)?, even.vector())));
        here.map_or(even, Wind::of)
    }
    /// A storm that builds up, rains hard for about an hour and moves away.
    pub fn rain_now(&self) -> f64 {
        let min = self.at as f64 / 60.0;
        let (rise, fall) = ((min - 5.0) / 30.0, (135.0 - min) / 45.0);
        self.rain * rise.min(fall).clamp(0.0, 1.0)
    }

    /// Move on by one step of [`Self::STEP`] seconds.
    pub fn step(&mut self) {
        let dt = Self::STEP as f64;
        self.at += Self::STEP;
        // Both wander and return, with a memory of about twenty minutes.
        let keep = (-dt / 1200.0).exp();
        let fresh = (1.0 - keep * keep).sqrt();
        self.sway[0] = self.sway[0] * keep + 0.10 * fresh * self.rng.normal();
        self.sway[1] = self.sway[1] * keep + 7.0 * fresh * self.rng.normal();
        let wind = self.wind_now();
        self.fire
            .advance(&self.bed, wind, self.at as f64, &mut self.rng);
        if let Some(river) = &self.region.river {
            let rain: Vec<f64> = self.uneven.iter().map(|u| u * self.rain_now()).collect();
            self.river.advance(river, &rain, &self.wetness, dt);
        }
    }

    /// Readings of the sensors that report at this moment, each once a minute,
    /// in the form a ChirpStack server sends.
    pub fn readings(&mut self) -> Vec<Value> {
        let turn = (self.at % 60) / Self::STEP;
        let mut out = Vec::new();
        let mut send = |slot: u64, id: &str, object: Value| {
            if slot % (60 / Self::STEP) == turn {
                out.push(json!({ "deviceInfo": { "devEui": id }, "object": object }));
            }
        };
        let tenth = |v: f64| (v * 10.0).round() / 10.0;
        for (i, at) in ground::smoke_at(&self.region.grid).into_iter().enumerate() {
            let burnt = self
                .region
                .grid
                .cell(at)
                .is_some_and(|c| self.fire.arrived[c].is_finite());
            if burnt {
                continue; // the fire has destroyed it
            }
            let smoke = if self.fire.is_burning() && i as u64 % 12 == turn {
                self.fire.smoke(&self.region, self.wind_at(at), at)
            } else {
                0.0
            };
            let air = (0.3 + smoke + 0.15 * self.rng.normal()).max(0.0);
            send(
                i as u64,
                &ground::smoke_id(i),
                json!({ "co": tenth(air), "battery": 96 - i % 7 }),
            );
        }
        if let Some(river) = &self.region.river {
            for (i, g) in river.file.gauges.iter().enumerate() {
                let depth = self.river.depth[river.reach_at(g.along_m)];
                let gap = g.above_bed - 0.25f64.max(depth) + 0.02 * self.rng.normal();
                let value = json!({ "distance": (gap * 100.0).round() / 100.0, "battery": 91 });
                send(3 + i as u64, GAUGES[i], value);
            }
        }
        for (i, id) in RAIN.iter().enumerate() {
            let rate = self.rain_now() * self.rng.factor(0.12);
            send(
                7 + i as u64,
                id,
                json!({ "rain_rate": tenth(rate), "battery": 88 }),
            );
        }
        for (i, (id, km)) in WEATHER.iter().zip(ground::WEATHER_KM).enumerate() {
            let wind = self.wind_at(km.map(|v| v * 1000.0));
            send(
                10 + i as u64,
                id,
                json!({ "wind_speed": tenth((wind.speed + 0.3 * self.rng.normal()).max(0.0)),
                "wind_direction": (wind.from + 3.0 * self.rng.normal()).rem_euclid(360.0).round(), "battery": 99 }),
            );
        }
        out
    }

    /// Whether the fire or the water has reached a place.
    pub fn reached(&self, place: usize) -> bool {
        let Some(p) = self.region.places.get(place) else {
            return false;
        };
        let edge = p.radius_m + self.region.grid.cell_m()[0] * 1.5;
        let near = self.region.grid.around(self.region.place_m(p), edge);
        near.iter()
            .any(|c| self.region.fuel[*c] != Fuel::None && self.fire.arrived[*c].is_finite())
            || self
                .region
                .flood_level(p)
                .is_some_and(|(reach, over)| self.river.depth[reach] >= over)
    }

    /// The state of every cell: 0 untouched, 1 burning, 2 burnt, 3 under water.
    pub fn ground(&self) -> Vec<u8> {
        let wet = self.region.flooded(&self.river.depth);
        (0..self.region.grid.len())
            .map(|c| match () {
                () if self.fire.burning(c) => 1,
                () if self.fire.arrived[c].is_finite() => 2,
                () if wet[c] && self.region.height[c] > 0.0 => 3,
                () => 0,
            })
            .collect()
    }
}
