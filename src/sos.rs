//! SOS reports from the Wi-Fi page or logged from a voice call.

use crate::{
    alert::byte_enum,
    wire::{clip, Position, Reader, WireError},
    Priority, Time,
};
use serde::{Deserialize, Serialize};

pub const MAX_TEXT_CHARS: usize = 80;
/// Greek letters take two bytes in UTF-8.
const MAX_TEXT_BYTES: usize = 240;

byte_enum!(Need { Medical = 1, Trapped = 2, Fire = 3, Water = 4, Other = 5, Safe = 6,
    /// Sensors detected something. `people` then holds the number of sensors.
    Hazard = 7 });
byte_enum!(Source { WifiPage = 1, VoiceCall = 2, Sensor = 3 });

/// 128 random bits chosen by the sender. It makes retries harmless and acts as
/// the secret needed to read the report's status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReportId(pub [u8; 16]);

impl ReportId {
    pub fn parse(s: &str) -> Option<Self> {
        crate::wire::unhex(s)?.try_into().ok().map(Self)
    }
}
impl std::fmt::Display for ReportId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::wire::hex(&self.0))
    }
}
impl Serialize for ReportId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}
impl<'de> Deserialize<'de> for ReportId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::parse(&s).ok_or_else(|| serde::de::Error::custom("id must be 32 hex digits"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub id: ReportId,
    pub need: Need,
    #[serde(default = "wifi")]
    pub source: Source,
    #[serde(default)]
    pub at: Time,
    #[serde(default)]
    pub position: Option<Position>,
    #[serde(default)]
    pub accuracy_m: u16,
    #[serde(default = "one")]
    pub people: u16,
    #[serde(default)]
    pub injured: u16,
    #[serde(default)]
    pub battery: Option<u8>,
    #[serde(default)]
    pub text: String,
}
fn wifi() -> Source {
    Source::WifiPage
}
fn one() -> u16 {
    1
}

impl Report {
    /// Make any input safe to store. A person in danger is never turned away over
    /// a bad field, so values are corrected rather than refused.
    pub fn normalise(mut self, now: Time) -> Self {
        self.at = if self.at == 0 || self.at > now {
            now
        } else {
            self.at
        };
        self.people = self.people.clamp(1, 9999);
        self.injured = self.injured.min(self.people);
        self.battery = self.battery.filter(|b| *b <= 100);
        self.position = self.position.filter(|p| {
            p.lat_e6.unsigned_abs() <= 90_000_000 && p.lon_e6.unsigned_abs() <= 180_000_000
        });
        self.text = self
            .text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(MAX_TEXT_CHARS)
            .collect::<String>()
            .trim()
            .to_owned();
        self.text = clip(&self.text, MAX_TEXT_BYTES).to_owned();
        self
    }

    pub fn priority(&self) -> Priority {
        match self.need {
            Need::Medical | Need::Trapped | Need::Fire => Priority::P1,
            // Two sensors that agree are taken as real until someone has looked.
            Need::Hazard if self.people > 1 => Priority::P1,
            _ if self.injured > 0 => Priority::P1,
            Need::Water | Need::Other | Need::Hazard => Priority::P2,
            Need::Safe => Priority::P3,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let text = clip(&self.text, MAX_TEXT_BYTES);
        let mut b = Vec::with_capacity(40 + text.len());
        b.extend(self.id.0);
        b.extend([self.need as u8, self.source as u8]);
        b.extend((self.at.min(u32::MAX.into()) as u32).to_be_bytes());
        b.push(self.position.is_some().into());
        if let Some(p) = self.position {
            p.write(&mut b);
        }
        for v in [self.accuracy_m, self.people, self.injured] {
            b.extend(v.to_be_bytes());
        }
        b.push(self.battery.unwrap_or(0xFF));
        b.push(text.len() as u8);
        b.extend(text.as_bytes());
        b
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, WireError> {
        let mut r = Reader::new(bytes);
        let out = Self {
            id: ReportId(r.array()?),
            need: r.u8()?.try_into()?,
            source: r.u8()?.try_into()?,
            at: r.u32()?.into(),
            position: match r.u8()? {
                0 => None,
                1 => Some(Position::read(&mut r)?),
                _ => return Err(WireError::Invalid("position flag")),
            },
            accuracy_m: r.u16()?,
            people: r.u16()?,
            injured: r.u16()?,
            battery: match r.u8()? {
                0xFF => None,
                b @ 0..=100 => Some(b),
                _ => return Err(WireError::Invalid("battery")),
            },
            text: r.text(MAX_TEXT_BYTES)?,
        };
        r.finish()?;
        Ok(out)
    }
}
