//! Backhaul selection and operating modes.

use crate::{since, Time};
use serde::{Deserialize, Serialize};

/// Backhaul links, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    /// Fibre or cable.
    Terrestrial,
    /// A 5G or 4G modem on a surviving public network.
    Cellular,
    /// Starlink or a similar terminal.
    SatelliteBroadband,
    SatelliteMessaging,
    /// Messages from unit to unit over a voice radio, tens of kilometres.
    VhfUhf,
    /// The same over LoRa.
    Mesh,
}
impl Link {
    pub const ALL: [Link; 6] = [
        Link::Terrestrial,
        Link::Cellular,
        Link::SatelliteBroadband,
        Link::SatelliteMessaging,
        Link::VhfUhf,
        Link::Mesh,
    ];
    /// Can carry the operators' core traffic.
    pub fn is_broadband(self) -> bool {
        matches!(
            self,
            Link::Terrestrial | Link::Cellular | Link::SatelliteBroadband
        )
    }
    /// Reaches 112 without another unit.
    pub fn is_direct(self) -> bool {
        !matches!(self, Link::VhfUhf | Link::Mesh)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LinkState {
    pub link: Link,
    pub up: bool,
    /// Set by an operator, so probes are ignored.
    pub manual: bool,
    /// Last round trip to 112, in milliseconds.
    pub rtt_ms: Option<u32>,
    /// What the device says about itself, such as "5G, 72%".
    pub detail: Option<String>,
    #[serde(skip)]
    fails: u8,
    #[serde(skip)]
    good_since: Option<Time>,
}

/// Turns raw probe results into a steady up/down state. A link is dropped after
/// three failed probes and trusted again after 15 good seconds, so a flapping
/// link cannot make the cell appear and disappear.
#[derive(Debug, Clone)]
pub struct LinkManager([LinkState; 6]);

impl Default for LinkManager {
    fn default() -> Self {
        Self(Link::ALL.map(|link| LinkState {
            link,
            up: false,
            manual: false,
            rtt_ms: None,
            detail: None,
            fails: 0,
            good_since: None,
        }))
    }
}
impl LinkManager {
    pub const MAX_FAILS: u8 = 3;
    pub const SETTLE: Time = 15;

    pub fn probe(&mut self, link: Link, ok: bool, now: Time) {
        let Some(s) = self.0.iter_mut().find(|s| s.link == link) else {
            return;
        };
        if s.manual {
            return;
        }
        if ok {
            s.fails = 0;
            let start = s.good_since.filter(|t| *t <= now).unwrap_or(now);
            s.good_since = Some(start);
            s.up |= since(start, now) >= Self::SETTLE;
        } else {
            s.good_since = None;
            s.fails = s.fails.saturating_add(1);
            if s.fails >= Self::MAX_FAILS {
                s.up = false;
                s.rtt_ms = None;
            }
        }
    }
    /// Operator override, effective at once. `None` returns the link to its probe.
    pub fn force(&mut self, link: Link, up: Option<bool>) {
        if let Some(s) = self.0.iter_mut().find(|s| s.link == link) {
            s.up = up.unwrap_or(false);
            s.manual = up.is_some();
            (s.fails, s.good_since) = (0, None);
        }
    }
    /// A device says for certain whether it works. An operator's choice stands.
    pub fn set(&mut self, link: Link, up: bool) {
        if let Some(s) = self.0.iter_mut().find(|s| s.link == link && !s.manual) {
            s.up = up;
        }
    }
    pub fn best(&self) -> Option<Link> {
        self.0.iter().find(|s| s.up).map(|s| s.link)
    }
    /// Working links that reach 112 without another unit, best first.
    pub fn direct(&self) -> Vec<Link> {
        let up = self.0.iter().filter(|s| s.up && s.link.is_direct());
        up.map(|s| s.link).collect()
    }
    pub fn is_up(&self, link: Link) -> bool {
        self.0.iter().any(|s| s.link == link && s.up)
    }
    /// Record a measured round trip.
    pub fn measured(&mut self, link: Link, rtt: std::time::Duration, now: Time) {
        self.probe(link, true, now);
        if let Some(s) = self.0.iter_mut().find(|s| s.link == link) {
            s.rtt_ms = u32::try_from(rtt.as_millis()).ok();
        }
    }
    pub fn describe(&mut self, link: Link, detail: Option<String>) {
        if let Some(s) = self.0.iter_mut().find(|s| s.link == link) {
            s.detail = detail;
        }
    }
    pub fn best_direct(&self) -> Option<Link> {
        self.best().filter(|l| l.is_direct())
    }
    pub fn states(&self) -> &[LinkState] {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Connected,
    Isolated,
    LowPower,
    Relay,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ModeMachine {
    low: bool,
}
impl ModeMachine {
    const ENTER_LOW: u8 = 30;
    const LEAVE_LOW: u8 = 35;

    /// The best mode the unit can run right now. The gap between entering and
    /// leaving low power stops the mode from bouncing.
    pub fn step(&mut self, battery: u8, lte_ok: bool, best: Option<Link>) -> Mode {
        self.low = if self.low {
            battery < Self::LEAVE_LOW
        } else {
            battery < Self::ENTER_LOW
        };
        match (lte_ok, self.low, best) {
            (false, ..) => Mode::Relay,
            (_, true, _) => Mode::LowPower,
            (.., Some(l)) if l.is_broadband() => Mode::Connected,
            _ => Mode::Isolated,
        }
    }
}
