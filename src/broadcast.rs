//! Hand-off to the cell broadcast function of an LTE cell.
//!
//! This crate decides *what* may be broadcast. The transmitter sits behind
//! [`CellBroadcast`]; the only implementation here writes to memory.

use crate::{
    alert::{Alert, Kind, Severity, Verified},
    codes,
};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Warning {
    #[serde(serialize_with = "crate::alert::as_text")]
    pub alert_id: u64,
    /// Cell-broadcast category (3GPP TS 23.041).
    pub message_identifier: u16,
    pub repeat_every_s: u16,
    pub el: String,
    pub en: String,
}

impl Warning {
    /// Only a [`Verified`] alert can become a warning. During a drill it goes out
    /// in the category for tests, which phones show only if asked to, and says so.
    pub fn new(v: &Verified, drill: bool) -> Self {
        let a = v.alert();
        let join = |base: &str| match (base, a.text.as_str()) {
            (b, "") => b.to_owned(),
            ("", t) => t.to_owned(),
            (b, t) => format!("{b} {t}"),
        };
        let (el, en) = codes::lookup(a.code).map_or(("", ""), |i| (i.el, i.en));
        let (mut el, mut en) = (join(el), join(en));
        if drill {
            (el, en) = (format!("ΑΣΚΗΣΗ. {el}"), format!("EXERCISE. {en}"));
        }
        Self {
            alert_id: a.id,
            message_identifier: if drill { TEST } else { category(a) },
            repeat_every_s: repeat(a),
            el,
            en,
        }
    }
}

/// Cell-broadcast category for tests.
const TEST: u16 = 4380;
fn category(a: &Alert) -> u16 {
    match (a.kind, a.severity) {
        (Kind::Test, _) => TEST,
        (_, Severity::Extreme) => 4370,
        (_, Severity::Severe) => 4371,
        (_, Severity::Advice) => 4373,
    }
}
fn repeat(a: &Alert) -> u16 {
    match a.severity {
        Severity::Extreme => 10,
        Severity::Severe => 30,
        Severity::Advice => 60,
    }
}

/// Implemented by the adapter for a real LTE cell.
pub trait CellBroadcast: Send {
    /// Start a warning, or replace the one with the same id.
    fn show(&mut self, w: Warning);
    fn stop(&mut self, alert_id: u64);
}

#[derive(Default)]
pub struct MemoryCell(pub Vec<Warning>);
impl CellBroadcast for MemoryCell {
    fn show(&mut self, w: Warning) {
        self.stop(w.alert_id);
        self.0.push(w);
    }
    fn stop(&mut self, id: u64) {
        self.0.retain(|w| w.alert_id != id);
    }
}
