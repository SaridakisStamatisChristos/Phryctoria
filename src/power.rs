//! The unit's energy: what the battery holds, how long it lasts, which parts go
//! off first, and when the generator runs. Nothing here touches a device.

use crate::{links::Link, sensors::SensorError, Time};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The energy file. Percentages are of a full battery.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub battery_wh: f64,
    /// Never counted on, as the last of a battery is uncertain and wears it out.
    #[serde(default = "ten")]
    pub reserve: u8,
    /// `vedirect=DEVICE` or `gx=HOST:502`.
    #[serde(default)]
    pub meters: Vec<String>,
    #[serde(default)]
    pub loads: Vec<Load>,
    pub generator: Option<Generator>,
}
fn ten() -> u8 {
    10
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Load {
    pub name: String,
    pub watts: f64,
    /// Goes off below this charge. Without it, the part always stays on.
    pub off_below: Option<u8>,
    /// Called with "on" or "off".
    pub switch: Option<PathBuf>,
    /// This part is the responders' 5G cell, which has a switch of its own.
    #[serde(default)]
    pub cell5g: bool,
    /// The way to 112 that runs through this part. While it is the only one, it
    /// stays on until half the charge at which it would go off.
    pub link: Option<Link>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Generator {
    pub switch: PathBuf,
    /// Starts by itself. Exhaust gas kills, and so does a machine that starts
    /// under someone's hands, so this must be asked for.
    #[serde(default)]
    pub automatic: bool,
    #[serde(default = "quarter")]
    pub start_below: u8,
    #[serde(default = "most")]
    pub stop_above: u8,
    #[serde(default = "eight")]
    pub longest_h: f64,
}
fn quarter() -> u8 {
    25
}
fn most() -> u8 {
    80
}
fn eight() -> f64 {
    8.0
}

impl Plan {
    pub fn load(json: &str) -> Result<Self, SensorError> {
        let p: Self = serde_json::from_str(json)?;
        let bad = |what: &str, why| Err(SensorError::Config(what.into(), why));
        if !(p.battery_wh > 0.0 && p.battery_wh.is_finite()) || p.reserve > 50 {
            return bad(
                "battery",
                "battery_wh must be above 0 and reserve at most 50",
            );
        }
        for (i, l) in p.loads.iter().enumerate() {
            if p.loads[..i].iter().any(|o| o.name == l.name) {
                return bad(&l.name, "the name is listed twice");
            }
            if !(l.watts >= 0.0 && l.watts.is_finite()) {
                return bad(&l.name, "watts must be 0 or more");
            }
            let Some(at) = l.off_below else { continue };
            if at <= p.reserve || at > 89 {
                return bad(&l.name, "off_below must lie between the reserve and 89");
            }
            if l.switch.is_some() == l.cell5g {
                return bad(&l.name, "off_below needs either a switch or cell5g");
            }
        }
        if let Some(g) = &p.generator {
            if g.start_below >= g.stop_above || g.stop_above > 100 {
                return bad("generator", "start_below must be less than stop_above");
            }
            if !(0.5..=48.0).contains(&g.longest_h) {
                return bad("generator", "longest_h must be 0.5 to 48");
            }
        }
        Ok(p)
    }
}

/// What one meter says. Each reports only what it knows.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reading {
    pub charge: Option<f64>,
    /// Into the battery; out of it is negative.
    pub battery_w: Option<f64>,
    pub solar_w: Option<f64>,
    pub volts: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    #[default]
    Auto,
    On,
    Off,
}

/// A part, or the generator, as it is and as it should be.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Switch {
    pub choice: Choice,
    pub on: bool,
    pub since: Time,
    pub fault: Option<String>,
}
impl Switch {
    fn set(&mut self, on: bool, now: Time) {
        if self.on != on {
            (self.on, self.since) = (on, now);
        }
    }
}

/// A value with the time it was heard.
type Heard = Option<(f64, Time)>;

pub struct Power {
    pub plan: Plan,
    charge: Heard,
    battery_w: Heard,
    solar_w: Heard,
    volts: Heard,
    /// What all parts use together, averaged over minutes.
    use_w: Heard,
    pub loads: Vec<Switch>,
    pub generator: Switch,
    /// The charge has been too low since.
    low: Option<Time>,
    /// Failed starts in a row, and no new one before this time.
    failed: u8,
    rest: Time,
}

impl Power {
    /// A meter that is silent for so long no longer counts.
    const STALE: Time = 120;
    /// Time over which the use is averaged, in seconds.
    const SMOOTH: f64 = 600.0;
    /// A part comes back at this much more charge, and not before this time.
    const BACK: f64 = 10.0;
    const PAUSE: Time = 600;
    /// The charge must stay low this long before the generator starts.
    const SURE: Time = 60;
    /// A generator charges the battery by then, or something is wrong.
    const WARM: Time = 300;
    const TRIES: u8 = 3;
    const REST: Time = 1800;

    pub fn new(plan: Plan, now: Time) -> Self {
        let on = Switch {
            on: true,
            since: now,
            ..Switch::default()
        };
        Self {
            loads: vec![on; plan.loads.len()],
            plan,
            charge: None,
            battery_w: None,
            solar_w: None,
            volts: None,
            use_w: None,
            generator: Switch::default(),
            low: None,
            failed: 0,
            rest: 0,
        }
    }

    fn fresh(h: Heard, now: Time) -> Option<f64> {
        h.filter(|(_, t)| now.abs_diff(*t) < Self::STALE)
            .map(|h| h.0)
    }
    pub fn charge(&self, now: Time) -> Option<f64> {
        Self::fresh(self.charge, now)
    }

    pub fn feed(&mut self, r: Reading, now: Time) {
        let sane = |v: Option<f64>, most: f64| v.filter(|v| v.abs() <= most);
        for (to, from) in [
            (
                &mut self.charge,
                sane(r.charge, 100.0).filter(|c| *c >= 0.0),
            ),
            (&mut self.battery_w, sane(r.battery_w, 1e6)),
            (&mut self.solar_w, sane(r.solar_w, 1e6)),
            (&mut self.volts, sane(r.volts, 1e3)),
        ] {
            if let Some(v) = from {
                *to = Some((v, now));
            }
        }
        // With the generator on, nobody measures what the parts use.
        let Some(battery) = Self::fresh(self.battery_w, now).filter(|_| !self.generator.on) else {
            return;
        };
        let used = (Self::fresh(self.solar_w, now).unwrap_or(0.0) - battery).max(0.0);
        self.use_w = Some(match self.use_w {
            Some((old, t)) => {
                let part = 1.0 - (-(now.saturating_sub(t) as f64) / Self::SMOOTH).exp();
                (old + (used - old) * part, now)
            }
            None => (used, now),
        });
    }

    /// Hours until the reserve is reached with no sun and no generator.
    pub fn hours_left(&self, now: Time) -> Option<f64> {
        let (charge, used) = (self.charge(now)?, self.use_w?.0);
        let wh = (charge - f64::from(self.plan.reserve)).max(0.0) / 100.0 * self.plan.battery_wh;
        (used >= 1.0).then(|| (wh / used).min(999.0))
    }

    /// Decide what is on. `ways` are the links that reach 112 now.
    pub fn step(&mut self, ways: &[Link], now: Time) {
        let charge = self.charge(now);
        for (s, l) in self.loads.iter_mut().zip(&self.plan.loads) {
            let on = match (s.choice, l.off_below, charge) {
                (Choice::On, ..) | (_, None, _) => true,
                (Choice::Off, ..) => false,
                // Blind, so nothing changes.
                (.., None) => s.on,
                (_, Some(at), Some(c)) => {
                    let lifeline = l.link.is_some_and(|w| ways == [w]);
                    let at = f64::from(at) * if lifeline { 0.5 } else { 1.0 };
                    if s.on {
                        c >= at
                    } else {
                        c >= at + Self::BACK && now.abs_diff(s.since) >= Self::PAUSE
                    }
                }
            };
            s.set(on, now);
        }
        self.step_generator(charge, now);
    }

    fn step_generator(&mut self, charge: Option<f64>, now: Time) {
        let Some(g) = &self.plan.generator else {
            return;
        };
        let low = charge.is_some_and(|c| c < f64::from(g.start_below));
        self.low = if low { self.low.or(Some(now)) } else { None };
        let ran = now.saturating_sub(self.generator.since);
        if self.generator.on {
            let charging = Self::fresh(self.battery_w, now).map(|w| w > 0.0);
            if charging == Some(true) {
                self.failed = 0;
                self.generator.fault = None;
            }
            let full = charge.is_some_and(|c| c >= f64::from(g.stop_above));
            let too_long = ran as f64 >= g.longest_h * 3600.0;
            let useless = ran >= Self::WARM && charging == Some(false);
            let chosen = self.generator.choice;
            if chosen == Choice::Off || too_long || (chosen == Choice::Auto && (full || useless)) {
                self.generator.set(false, now);
                self.rest = now + Self::REST;
                if too_long {
                    self.generator.fault = Some("it ran as long as it may".into());
                    self.generator.choice = Choice::Auto;
                } else if useless && chosen == Choice::Auto {
                    self.failed += 1;
                    self.generator.fault = Some("it did not charge the battery".into());
                }
            }
            return;
        }
        let sure = self
            .low
            .is_some_and(|t| now.saturating_sub(t) >= Self::SURE);
        let may = g.automatic && self.failed < Self::TRIES && now >= self.rest;
        match self.generator.choice {
            Choice::On => self.generator.set(true, now),
            Choice::Auto if sure && may => self.generator.set(true, now),
            _ => {}
        }
    }

    /// An operator decides about a part by its name, or about the generator.
    pub fn choose(&mut self, part: Option<&str>, c: Choice) -> bool {
        let s = match part {
            None if self.plan.generator.is_some() => {
                (self.failed, self.rest) = (0, 0);
                self.generator.fault = None;
                Some(&mut self.generator)
            }
            None => None,
            Some(p) => {
                let can = |l: &Load| l.name == p && (l.switch.is_some() || l.cell5g);
                let i = self.plan.loads.iter().position(can);
                i.map(|i| &mut self.loads[i])
            }
        };
        s.map(|s| s.choice = c).is_some()
    }

    /// Too little energy is left for the responders' 5G cell.
    pub fn stops_cell5g(&self) -> bool {
        let mut all = self.loads.iter().zip(&self.plan.loads);
        all.any(|(s, l)| l.cell5g && !s.on)
    }

    pub fn view(&self, now: Time) -> serde_json::Value {
        let whole = |h: Heard| Self::fresh(h, now).map(f64::round);
        let both = self.loads.iter().zip(&self.plan.loads);
        let loads: Vec<_> = both
            .map(|(s, l)| {
                serde_json::json!({ "name": l.name, "watts": l.watts, "off_below": l.off_below,
                    "fixed": l.switch.is_none() && !l.cell5g, "state": s })
            })
            .collect();
        serde_json::json!({
            "charge": whole(self.charge), "battery_w": whole(self.battery_w), "solar_w": whole(self.solar_w),
            "volts": Self::fresh(self.volts, now), "use_w": self.use_w.map(|u| u.0.round()),
            "hours": self.hours_left(now), "loads": loads,
            "generator": self.plan.generator.as_ref().map(|g| serde_json::json!({
                "automatic": g.automatic, "start_below": g.start_below, "state": self.generator })),
        })
    }
}

/// Reads the text that Victron's devices send every second over VE.Direct.
#[derive(Default)]
pub struct VeDirect {
    sum: u8,
    line: Vec<u8>,
    /// Inside a command in hexadecimal, which may come between two lines.
    hex: bool,
    fields: Vec<(String, i64)>,
}
impl VeDirect {
    /// Returns a reading at the end of each block whose check sum is right.
    pub fn push(&mut self, b: u8) -> Option<Reading> {
        let after_checksum = self.line.starts_with(b"Checksum\t");
        if b == b':' && !after_checksum && self.line.is_empty() {
            self.hex = true;
        }
        if self.hex {
            self.hex = b != b'\n';
            return None;
        }
        self.sum = self.sum.wrapping_add(b);
        if after_checksum {
            // This byte, whatever it is, brings the sum of the block to zero.
            self.line.clear();
            let fields = std::mem::take(&mut self.fields);
            let good = std::mem::take(&mut self.sum) == 0;
            return good.then(|| Self::read(&fields));
        }
        match b {
            b'\r' => {}
            b'\n' => {
                let line = String::from_utf8_lossy(&self.line).into_owned();
                self.line.clear();
                if let Some((k, v)) = line.split_once('\t') {
                    if let Ok(v) = v.trim().parse() {
                        self.fields.push((k.to_owned(), v));
                    }
                }
            }
            _ => self.line.push(b),
        }
        if self.line.len() > 64 || self.fields.len() > 64 {
            *self = Self::default();
        }
        None
    }
    fn read(f: &[(String, i64)]) -> Reading {
        let get = |k: &str| f.iter().find(|(n, _)| n == k).map(|(_, v)| *v as f64);
        let (volts, charge) = (get("V").map(|v| v / 1000.0), get("SOC").map(|s| s / 10.0));
        // A solar charger knows only its own current, not the battery's.
        let battery = get("P").or_else(|| Some(get("V")? * get("I")? / 1e6));
        Reading {
            charge,
            battery_w: battery.filter(|_| get("PPV").is_none()),
            solar_w: get("PPV"),
            volts,
        }
    }
}

/// Modbus/TCP, as spoken by Victron's GX devices, for the whole system at once.
pub mod gx {
    use super::Reading;

    /// Battery volts, amperes, watts and charge; and the power of the panels.
    pub const QUESTIONS: [(u16, u16); 2] = [(840, 4), (850, 1)];
    const SYSTEM: u8 = 100;

    /// Ask for `n` registers from `at`.
    pub fn ask(at: u16, n: u16) -> Vec<u8> {
        let mut m = vec![0, 1, 0, 0, 0, 6, SYSTEM, 3];
        m.extend(at.to_be_bytes());
        m.extend(n.to_be_bytes());
        m
    }
    /// The registers in an answer.
    pub fn answer(m: &[u8], n: u16) -> Option<Vec<u16>> {
        let size = usize::from(n) * 2;
        let good = m.len() == 9 + size && m[6] == SYSTEM && m[7] == 3 && usize::from(m[8]) == size;
        good.then(|| {
            let (pairs, _) = m[9..].as_chunks::<2>();
            pairs.iter().map(|p| u16::from_be_bytes(*p)).collect()
        })
    }
    pub fn read(battery: &[u16], solar: Option<u16>) -> Option<Reading> {
        let &[volts, _, watts, charge] = battery else {
            return None;
        };
        // A system with no battery monitor says zero for everything.
        let works = volts > 0;
        works.then(|| Reading {
            charge: Some(f64::from(charge)),
            battery_w: Some(f64::from(watts.cast_signed())),
            solar_w: solar.map(f64::from),
            volts: Some(f64::from(volts) / 10.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Time = 1_800_000_000;
    fn power(automatic: bool) -> Power {
        let json = format!(
            r#"{{"battery_wh": 2500, "loads": [
                {{"name": "Unit", "watts": 60}},
                {{"name": "Starlink", "watts": 75, "off_below": 30, "switch": "/s", "link": "satellite_broadband"}},
                {{"name": "5G", "watts": 120, "off_below": 50, "cell5g": true}}],
              "generator": {{"switch": "/g", "automatic": {automatic}}}}}"#
        );
        Power::new(Plan::load(&json).unwrap(), T)
    }
    fn at(charge: f64, battery_w: f64) -> Reading {
        Reading {
            charge: Some(charge),
            battery_w: Some(battery_w),
            ..Reading::default()
        }
    }
    /// Lives through some minutes with the same readings.
    fn pass(p: &mut Power, from: Time, minutes: u64, r: Reading, ways: &[Link]) -> Time {
        for t in (from..from + minutes * 60).step_by(10) {
            p.feed(r, t);
            p.step(ways, t);
        }
        from + minutes * 60
    }
    fn on(p: &Power) -> Vec<bool> {
        p.loads.iter().map(|l| l.on).collect()
    }

    #[test]
    fn the_example_plan_is_sound() {
        let p = Plan::load(include_str!("../deploy/power.example.json")).unwrap();
        assert!(!p.loads.is_empty() && p.generator.is_some_and(|g| !g.automatic));
    }

    #[test]
    fn wrong_plans_are_refused() {
        for bad in [
            r#"{"battery_wh": 0}"#,
            r#"{"battery_wh": 100, "reserve": 80}"#,
            r#"{"battery_wh": 100, "loads": [{"name": "a", "watts": -1}]}"#,
            r#"{"battery_wh": 100, "loads": [{"name": "a", "watts": 1, "off_below": 40}]}"#,
            r#"{"battery_wh": 100, "loads": [{"name": "a", "watts": 1, "off_below": 5, "switch": "/s"}]}"#,
            r#"{"battery_wh": 100, "loads": [{"name": "a", "watts": 1}, {"name": "a", "watts": 1}]}"#,
            r#"{"battery_wh": 100, "generator": {"switch": "/g", "start_below": 80}}"#,
            r#"{"battery_wh": 100, "typo": 1}"#,
        ] {
            assert!(Plan::load(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn hours_left_leave_the_sun_and_the_reserve_out() {
        let mut p = power(false);
        assert_eq!(p.hours_left(T), None);
        let r = Reading {
            solar_w: Some(150.0),
            ..at(60.0, -50.0)
        };
        let t = pass(&mut p, T, 5, r, &[]);
        // 200 W in use; half of 2500 Wh above the reserve of 10%.
        assert!((p.hours_left(t - 10).unwrap() - 6.25).abs() < 0.01);
        // A short peak hardly moves the estimate.
        p.feed(at(60.0, -900.0), t);
        assert!(p.hours_left(t).unwrap() > 5.0);
        assert_eq!(p.hours_left(t + 121), None, "the meter fell silent");
    }

    #[test]
    fn the_least_important_parts_go_first_and_come_back_later() {
        let mut p = power(false);
        let mut t = pass(&mut p, T, 2, at(51.0, -200.0), &[]);
        assert_eq!(on(&p), [true, true, true]);
        t = pass(&mut p, t, 1, at(49.0, -200.0), &[]);
        assert!(on(&p) == [true, true, false] && p.stops_cell5g());
        t = pass(&mut p, t, 1, at(29.0, -200.0), &[]);
        assert_eq!(on(&p), [true, false, false], "the unit itself stays on");
        // A little more charge does not bring them back, nor does a moment of it.
        t = pass(&mut p, t, 30, at(39.0, 50.0), &[]);
        assert_eq!(on(&p), [true, false, false]);
        t = pass(&mut p, t, 1, at(41.0, 50.0), &[]);
        assert_eq!(on(&p), [true, true, false]);
        pass(&mut p, t, 1, at(60.0, 50.0), &[]);
        assert_eq!(on(&p), [true, true, true]);
    }

    #[test]
    fn the_only_way_to_112_stays_on_longer() {
        let sat = [Link::SatelliteBroadband];
        let both = [Link::Cellular, Link::SatelliteBroadband];
        let mut p = power(false);
        let t = pass(&mut p, T, 1, at(20.0, -100.0), &sat);
        assert!(p.loads[1].on);
        pass(&mut p, t, 1, at(14.0, -100.0), &sat);
        assert!(!p.loads[1].on);
        let mut p = power(false);
        pass(&mut p, T, 1, at(20.0, -100.0), &both);
        assert!(!p.loads[1].on, "there is another way");
    }

    #[test]
    fn a_silent_meter_changes_nothing_and_an_operator_decides() {
        let mut p = power(true);
        p.feed(at(20.0, -100.0), T);
        p.step(&[], T + 500);
        assert_eq!(on(&p), [true, true, true]);
        assert!(!p.generator.on);
        assert!(p.choose(Some("Starlink"), Choice::Off));
        assert!(!p.choose(Some("Unit"), Choice::Off), "it has no switch");
        assert!(!p.choose(Some("?"), Choice::Off));
        p.step(&[], T + 501);
        assert_eq!(on(&p), [true, false, true]);
        p.choose(Some("Starlink"), Choice::On);
        pass(&mut p, T + 600, 2, at(12.0, -100.0), &[]);
        assert!(p.loads[1].on);
    }

    #[test]
    fn the_generator_starts_when_allowed_and_stops_when_full() {
        let mut p = power(false);
        pass(&mut p, T, 10, at(15.0, -100.0), &[]);
        assert!(!p.generator.on, "nobody asked for automatic starts");
        let mut p = power(true);
        p.feed(at(24.0, -100.0), T);
        p.step(&[], T);
        p.step(&[], T + 30);
        assert!(!p.generator.on, "a dip is not enough");
        let mut t = pass(&mut p, T + 30, 2, at(24.0, -100.0), &[]);
        assert!(p.generator.on);
        t = pass(&mut p, t, 60, at(79.0, 900.0), &[]);
        assert!(p.generator.on);
        // Nobody can tell the use while it runs, so the last figure stands.
        assert!((p.use_w.unwrap().0 - 100.0).abs() < 1.0);
        pass(&mut p, t, 1, at(80.0, 900.0), &[]);
        assert!(!p.generator.on && p.generator.fault.is_none());
    }

    #[test]
    fn a_generator_that_does_not_charge_is_stopped() {
        let mut p = power(true);
        let mut t = T;
        let mut starts = 0;
        let mut was = false;
        for _ in 0..6 * 24 {
            t = pass(&mut p, t, 10, at(20.0, -100.0), &[]);
            starts += usize::from(p.generator.on && !was);
            was = p.generator.on;
        }
        assert!(starts <= 3 && !p.generator.on);
        assert!(p.generator.fault.is_some());
        // An operator has refuelled it.
        assert!(p.choose(None, Choice::Auto));
        t = pass(&mut p, t, 3, at(20.0, -100.0), &[]);
        assert!(p.generator.on);
        t = pass(&mut p, t, 3, at(21.0, 800.0), &[]);
        assert!(p.choose(None, Choice::Off));
        pass(&mut p, t, 200, at(20.0, -100.0), &[]);
        assert!(!p.generator.on, "locked off while someone works on it");
    }

    #[test]
    fn a_generator_never_runs_for_ever() {
        let mut p = power(false);
        p.choose(None, Choice::On);
        let t = pass(&mut p, T, 7 * 60, at(60.0, 10.0), &[]);
        assert!(p.generator.on);
        pass(&mut p, t, 70, at(60.0, 10.0), &[]);
        assert!(!p.generator.on && p.generator.choice == Choice::Auto);
    }

    /// A block as a device sends it, with the right check sum.
    fn block(lines: &[(&str, &str)]) -> Vec<u8> {
        let mut b = Vec::new();
        for (k, v) in lines {
            b.extend(format!("\r\n{k}\t{v}").bytes());
        }
        b.extend(b"\r\nChecksum\t");
        let sum = b.iter().fold(0u8, |a, x| a.wrapping_add(*x));
        b.push(sum.wrapping_neg());
        b
    }
    fn hear(bytes: &[u8]) -> Vec<Reading> {
        let mut v = VeDirect::default();
        bytes.iter().filter_map(|b| v.push(*b)).collect()
    }

    #[test]
    fn victron_devices_are_understood() {
        let shunt = block(&[
            ("PID", "0xA389"),
            ("V", "26201"),
            ("I", "-4500"),
            ("P", "-118"),
            ("SOC", "876"),
            ("TTG", "1200"),
        ]);
        let solar = block(&[
            ("PID", "0xA053"),
            ("V", "26200"),
            ("I", "5000"),
            ("VPV", "60000"),
            ("PPV", "131"),
        ]);
        // A command in hexadecimal comes between two blocks.
        let all = [&shunt[..], b":A0002000148\n", &solar, &shunt].concat();
        let got = hear(&all);
        assert_eq!(got.len(), 3);
        assert_eq!(
            got[0],
            Reading {
                charge: Some(87.6),
                battery_w: Some(-118.0),
                solar_w: None,
                volts: Some(26.201)
            }
        );
        assert_eq!((got[1].solar_w, got[1].battery_w), (Some(131.0), None));
        let mut bad = shunt.clone();
        bad[20] ^= 1;
        assert!(hear(&bad).is_empty());
        // A reader that joins in the middle of a block catches the next one.
        assert_eq!(hear(&[&shunt[30..], &shunt].concat()).len(), 1);
    }

    #[test]
    fn a_gx_device_is_understood() {
        assert_eq!(gx::ask(840, 4), [0, 1, 0, 0, 0, 6, 100, 3, 3, 72, 0, 4]);
        let m = [
            0, 1, 0, 0, 0, 11, 100, 3, 8, 1, 6, 0xFF, 0xD3, 0xFF, 0x8A, 0, 87,
        ];
        let regs = gx::answer(&m, 4).unwrap();
        let r = gx::read(&regs, Some(131)).unwrap();
        assert_eq!(
            r,
            Reading {
                charge: Some(87.0),
                battery_w: Some(-118.0),
                solar_w: Some(131.0),
                volts: Some(26.2)
            }
        );
        assert_eq!(gx::answer(&m[..16], 4), None);
        assert_eq!(gx::answer(&[0, 1, 0, 0, 0, 3, 100, 0x83, 2], 4), None);
        assert_eq!(gx::read(&[0, 0, 0, 0], None), None);
    }
}
