//! The drill for a browser: the same units, 112 desk and forecasts, with the
//! page in the role of the officers and the weather.

use phryktoria::drill::{Scenario, Truth, World};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct Drill(World);

fn text(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

#[wasm_bindgen]
impl Drill {
    /// `begun` is the moment the drill starts, in Unix seconds.
    #[wasm_bindgen(constructor)]
    pub fn new(scenario: &str, seed: u32, begun: f64) -> Result<Drill, JsError> {
        let scenario = match scenario {
            "flood" => Scenario::Flood,
            _ => Scenario::Wildfire,
        };
        World::new(scenario, seed.into(), begun as u64)
            .map(Self)
            .map_err(text)
    }
    /// Start the fire at metres east and north of the map's corner, or at the
    /// usual spot. False if nothing burns there.
    pub fn ignite(&mut self, east: Option<f64>, north: Option<f64>) -> bool {
        let truth = &mut self.0.truth;
        match east.zip(north) {
            Some((x, y)) => truth.ignite([x, y], truth.at + 1),
            None => truth.ignite(Truth::START_M, Truth::START_AT),
        }
    }
    pub fn run(&mut self, seconds: u32) -> Result<(), JsError> {
        self.0.run(seconds.into()).map_err(text)
    }
    pub fn sign(&mut self, officer: u32) -> Result<bool, JsError> {
        self.0.sign(officer as usize).map_err(text)
    }
    pub fn set_wind(&mut self, speed: f64, from: f64) {
        if speed.is_finite() && from.is_finite() {
            self.0.truth.wind.speed = speed.clamp(0.0, 25.0);
            self.0.truth.wind.from = from.rem_euclid(360.0);
        }
    }
    pub fn set_rain(&mut self, mm_h: f64) {
        if mm_h.is_finite() {
            self.0.truth.rain = mm_h.clamp(0.0, 200.0);
        }
    }
    pub fn set_satellite(&mut self, up: bool) {
        self.0.set_satellite(up);
    }
    /// Everything on the screens, as JSON.
    pub fn view(&mut self) -> Result<String, JsError> {
        self.0.view().map(|v| v.to_string()).map_err(text)
    }
    /// One byte per cell: 0 untouched, 1 burning, 2 burnt, 3 under water.
    pub fn ground(&self) -> Vec<u8> {
        self.0.truth.ground()
    }
    /// Heights in metres, row by row from the south-west corner.
    pub fn heights(&self) -> Vec<f32> {
        self.0.truth.region.height.clone()
    }
    /// What grows in each cell: the codes of the fuel grid.
    pub fn fuel(&self) -> Vec<u8> {
        let r = &self.0.truth.region;
        r.fuel.iter().map(|f| *f as u8).collect()
    }
}
