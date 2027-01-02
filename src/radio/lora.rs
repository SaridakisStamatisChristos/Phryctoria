//! The LoRa radios a unit can drive, and the limits of the open bands.
//!
//! Two kinds are supported. An RNode is open firmware for many cheap boards. A
//! RUI3 module, such as the RAK3172, is sold ready and takes text commands. The
//! two do not hear each other, so all units of a group need the same kind.

use super::kiss;
use crate::{
    mesh::Radio,
    wire::{hex, unhex},
};

/// How the radio is set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub hz: u32,
    pub dbm: i8,
    pub spreading: u8,
    pub bandwidth_hz: u32,
}
impl Default for Settings {
    /// The one part of the open band that allows half a watt and a tenth of the
    /// time. The power here is what every module can do.
    fn default() -> Self {
        Self {
            hz: 869_525_000,
            dbm: 14,
            spreading: 9,
            bandwidth_hz: 125_000,
        }
    }
}

/// Parts of the open bands in Europe: from, to, strongest signal in dBm, and the
/// share of each hour. From EN 300 220; the State can assign something better.
const BANDS: [(u32, u32, i8, f64); 3] = [
    (868_000_000, 868_600_000, 14, 0.01),
    (869_400_000, 869_650_000, 27, 0.10),
    (433_050_000, 434_790_000, 10, 0.10),
];

impl Settings {
    /// The share of each hour the band allows, or what is wrong.
    pub fn open_band(&self) -> Result<f64, String> {
        let half = self.bandwidth_hz / 2;
        let inside = |b: &&(u32, u32, i8, f64)| self.hz - half >= b.0 && self.hz + half <= b.1;
        let band = BANDS.iter().find(inside);
        let &(.., most, duty) = band.ok_or(
            "this frequency is not in an open band (868.0-868.6, 869.4-869.65 or 433.05-434.79 MHz)",
        )?;
        if self.dbm > most {
            return Err(format!("this band allows at most {most} dBm"));
        }
        Ok(duty)
    }
    pub fn check(&self) -> Result<(), &'static str> {
        if !(137_000_000..=1_020_000_000).contains(&self.hz) {
            return Err("the frequency must be 137 to 1020 MHz");
        }
        if !(7..=12).contains(&self.spreading) {
            return Err("spreading must be 7 to 12");
        }
        if ![125_000, 250_000, 500_000].contains(&self.bandwidth_hz) {
            return Err("the bandwidth must be 125, 250 or 500 kHz");
        }
        if !(0..=27).contains(&self.dbm) {
            return Err("the power must be 0 to 27 dBm");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Rnode,
    Rui3,
}
impl Kind {
    /// What the time on the air is worked out from.
    pub fn modulation(self, s: &Settings) -> Radio {
        Radio {
            spreading: s.spreading.into(),
            bandwidth_hz: s.bandwidth_hz,
            coding: 1,
            // An RNode makes its start longer by itself.
            preamble: if self == Self::Rnode { 24 } else { 8 },
        }
    }
}

/// Words of the RNode protocol.
pub mod rnode {
    use super::{kiss, Settings};

    const DATA: u8 = 0x00;
    const FREQUENCY: u8 = 0x01;
    const BANDWIDTH: u8 = 0x02;
    const POWER: u8 = 0x03;
    const SPREADING: u8 = 0x04;
    const CODING: u8 = 0x05;
    const STATE: u8 = 0x06;
    const DETECT: u8 = 0x08;
    const ERROR: u8 = 0x90;
    const RESET: u8 = 0x55;

    /// Is there an RNode?
    pub fn hello() -> Vec<u8> {
        kiss::command(DETECT, &[0x73])
    }
    /// Is its radio on?
    pub fn ask_state() -> Vec<u8> {
        kiss::command(STATE, &[0xFF])
    }
    pub fn off() -> Vec<u8> {
        kiss::command(STATE, &[0])
    }
    pub fn start(s: &Settings) -> Vec<u8> {
        [
            kiss::command(FREQUENCY, &s.hz.to_be_bytes()),
            kiss::command(BANDWIDTH, &s.bandwidth_hz.to_be_bytes()),
            kiss::command(POWER, &[s.dbm.unsigned_abs()]),
            kiss::command(SPREADING, &[s.spreading]),
            kiss::command(CODING, &[5]),
            kiss::command(STATE, &[1]),
        ]
        .concat()
    }
    pub fn send(frame: &[u8]) -> Vec<u8> {
        kiss::command(DATA, frame)
    }

    #[derive(Debug, PartialEq)]
    pub enum Event {
        Here,
        On(bool),
        Frame(Vec<u8>),
        /// A setting, as the radio has taken it. Radios round the frequency.
        Set(&'static str, u32),
        Fault(&'static str),
        Restarted,
        Other,
    }
    pub fn read(kind: u8, body: &[u8]) -> Event {
        let number = || body.iter().fold(0u32, |n, b| n << 8 | u32::from(*b));
        match (kind, body) {
            (DATA, f) if !f.is_empty() => Event::Frame(f.to_vec()),
            (DETECT, [0x46]) => Event::Here,
            (STATE, [s]) => Event::On(*s == 1),
            (FREQUENCY, [_, _, _, _]) => Event::Set("frequency", number()),
            (BANDWIDTH, [_, _, _, _]) => Event::Set("bandwidth", number()),
            (POWER, [_]) => Event::Set("power", number()),
            (SPREADING, [_]) => Event::Set("spreading", number()),
            (RESET, _) => Event::Restarted,
            (ERROR, [code, ..]) => Event::Fault(match code {
                1 => "the radio did not start",
                2 => "the radio could not send",
                4 => "the radio's queue is full",
                6 => "the radio chip does not answer",
                _ => "the radio reports a fault",
            }),
            _ => Event::Other,
        }
    }
    /// Is this what was asked for? A frequency may be off by a few hertz.
    pub fn agrees(s: &Settings, what: &str, value: u32) -> bool {
        match what {
            "frequency" => value.abs_diff(s.hz) <= 1_000,
            "bandwidth" => value == s.bandwidth_hz,
            "power" => value == u32::from(s.dbm.unsigned_abs()),
            _ => value == u32::from(s.spreading),
        }
    }
}

/// Words of RUI3, the text commands of RAKwireless modules.
pub mod rui3 {
    use super::{hex, unhex, Settings};

    /// Each is answered with OK. The first may restart the module.
    pub const TO_RADIO_MODE: &str = "AT+NWM=0";
    pub const STOP_LISTENING: &str = "AT+PRECV=0";
    /// Until told otherwise.
    pub const LISTEN: &str = "AT+PRECV=65534";

    pub fn settings(s: &Settings) -> String {
        format!(
            "AT+P2P={}:{}:{}:0:8:{}",
            s.hz,
            s.spreading,
            s.bandwidth_hz / 1000,
            s.dbm
        )
    }
    pub fn send(frame: &[u8]) -> String {
        format!("AT+PSEND={}", hex(frame))
    }

    #[derive(Debug, PartialEq)]
    pub enum Line {
        Ok,
        Refused(String),
        Sent,
        Frame(Vec<u8>),
        /// The module has started anew.
        Restarted,
        Other,
    }
    pub fn read(line: &str) -> Line {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("+EVT:RXP2P:") {
            // Signal strength, its distance from the noise, and the content.
            let frame = rest.rsplit(':').next().and_then(unhex);
            return frame
                .filter(|f| !f.is_empty())
                .map_or(Line::Other, Line::Frame);
        }
        match line {
            "OK" => Line::Ok,
            l if l.starts_with("+EVT:TXP2P") => Line::Sent,
            l if l.starts_with("AT_") || l.starts_with("+CME ERROR") => Line::Refused(l.to_owned()),
            l if l.starts_with("Current Work Mode") => Line::Restarted,
            _ => Line::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_open_bands_have_their_limits() {
        let s = Settings::default();
        assert_eq!(s.open_band(), Ok(0.10));
        let at = |hz, dbm| Settings { hz, dbm, ..s }.open_band();
        assert_eq!(at(868_100_000, 14), Ok(0.01));
        assert!(at(868_100_000, 15).is_err() && at(869_525_000, 27).is_ok());
        // Half of this signal would lie outside.
        assert!(at(868_000_000, 14).is_err() && at(915_000_000, 14).is_err());
        let wide = Settings {
            bandwidth_hz: 500_000,
            ..s
        };
        assert!(wide.open_band().is_err());
        for bad in [
            Settings { spreading: 6, ..s },
            Settings {
                bandwidth_hz: 100,
                ..s
            },
            Settings { dbm: 40, ..s },
            Settings { hz: 1, ..s },
        ] {
            assert!(bad.check().is_err());
        }
    }

    #[test]
    fn an_rnode_is_understood() {
        use rnode::{agrees, read, Event};
        let s = Settings::default();
        // 869,525,000 Hz holds no byte that needs an escape; 0xC0 in a frame does.
        assert_eq!(
            &rnode::start(&s)[..7],
            [0xC0, 1, 0x33, 0xD3, 0xE6, 0x08, 0xC0]
        );
        assert_eq!(rnode::send(&[0xC0]), [0xC0, 0, 0xDB, 0xDC, 0xC0]);
        assert_eq!(read(8, &[0x46]), Event::Here);
        assert_eq!(read(6, &[1]), Event::On(true));
        assert_eq!(read(0, b"x"), Event::Frame(b"x".to_vec()));
        assert!(matches!(read(0x90, &[2]), Event::Fault(_)));
        let Event::Set(what, v) = read(1, &869_524_963u32.to_be_bytes()) else {
            panic!()
        };
        assert!(agrees(&s, what, v) && !agrees(&s, what, 868_000_000));
        assert!(agrees(&s, "power", 14) && !agrees(&s, "spreading", 7));
    }

    #[test]
    fn a_rui3_module_is_understood() {
        use rui3::{read, Line};
        assert_eq!(
            rui3::settings(&Settings::default()),
            "AT+P2P=869525000:9:125:0:8:14"
        );
        assert_eq!(rui3::send(&[3, 0xAA]).to_uppercase(), "AT+PSEND=03AA");
        assert_eq!(
            read("+EVT:RXP2P:-23:13:303130\r"),
            Line::Frame(b"010".to_vec())
        );
        assert_eq!(read("+EVT:RXP2P RECEIVE TIMEOUT"), Line::Other);
        assert_eq!(read("+EVT:RXP2P:-23:13:3z"), Line::Other);
        assert_eq!(read("+EVT:TXP2P DONE"), Line::Sent);
        assert_eq!(read("AT_BUSY_ERROR"), Line::Refused("AT_BUSY_ERROR".into()));
        assert_eq!(read("Current Work Mode: LoRa P2P."), Line::Restarted);
    }
}
