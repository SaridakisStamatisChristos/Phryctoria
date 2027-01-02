//! Phryktoria field-unit core.
//!
//! Everything a portable emergency unit must get right in software lives here:
//! signed alerts, SOS intake, a crash-safe outbox, the low-bandwidth mesh, link
//! selection and operating modes. Radio hardware sits behind traits.
//!
//! Time is always passed in (`now`, Unix seconds) so behaviour is testable.

// A panic in the field costs more than an error that someone can read.
#![cfg_attr(
    not(test),
    warn(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo
    )
)]

pub mod alert;
#[cfg(feature = "server")]
pub mod api;
pub mod broadcast;
pub mod camera;
pub mod cap;
pub mod cell5g;
pub mod centre;
pub mod codes;
#[cfg(feature = "server")]
pub mod desk;
pub mod drill;
pub mod envelope;
pub mod error;
pub mod fire;
pub mod flood;
pub mod forecast;
#[cfg(feature = "server")]
pub mod guard;
#[cfg(feature = "server")]
pub mod health;
pub mod keys;
pub mod links;
pub mod mesh;
pub mod node;
pub mod power;
pub mod radio;
pub mod random;
pub mod region;
pub mod replay;
pub mod rng;
pub mod sensors;
#[cfg(feature = "server")]
pub mod simdb;
pub mod sos;
pub mod store;
#[cfg(feature = "server")]
pub mod uplink;
pub mod view;
#[cfg(feature = "server")]
pub mod watch;
pub mod wind;
pub mod wire;

/// Unix time in seconds.
pub type Time = u64;

/// A faster clock for drills, shared by every program that gets the same setting:
/// `PHRYKTORIA_TRAINING=START,SPEED`, with the start in Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Training {
    pub start: f64,
    pub speed: f64,
}
impl Training {
    pub fn parse(s: &str) -> Option<Self> {
        let (start, speed) = s.split_once(',')?;
        let t = Self {
            start: start.trim().parse().ok()?,
            speed: speed.trim().parse().ok()?,
        };
        (t.start >= 0.0 && (1.0..=120.0).contains(&t.speed)).then_some(t)
    }
    fn at(self, real: f64) -> f64 {
        self.start + (real - self.start) * self.speed
    }
}
/// The training clock, if this program runs a drill. A setting that cannot be
/// read stops the program: a unit must never guess whether it is a drill.
#[allow(clippy::expect_used)]
pub fn training() -> Option<Training> {
    static SET: std::sync::OnceLock<Option<Training>> = std::sync::OnceLock::new();
    *SET.get_or_init(|| {
        let s = std::env::var("PHRYKTORIA_TRAINING").ok()?;
        Some(
            Training::parse(&s)
                .expect("PHRYKTORIA_TRAINING must be START,SPEED with a speed of 1 to 120"),
        )
    })
}

/// Current wall-clock time, or the drill's.
pub fn now() -> Time {
    let real = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    training().map_or(real, |t| t.at(real)) as Time
}

/// Seconds from `then` to `now`. A clock that was set back makes `then` lie in
/// the future. That counts as long ago: work that is due by the clock must then
/// run now, and must not wait until the wrong date comes round again.
pub fn since(then: Time, now: Time) -> Time {
    now.checked_sub(then).unwrap_or(Time::MAX)
}

/// This program did not exist before 2027. An earlier date means that the unit's
/// clock has lost its time, and then it can judge no alert's validity.
pub fn clock_is_lost(now: Time) -> bool {
    now < 1_798_761_600
}

/// Traffic classes, highest first. The order is the scheduling order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[repr(u8)]
pub enum Priority {
    /// Official alerts and cancellations.
    P0 = 0,
    /// SOS with danger to life.
    P1 = 1,
    /// Responder traffic and other SOS.
    P2 = 2,
    /// Status and "I am safe" notes.
    P3 = 3,
}

impl Priority {
    pub fn from_u8(n: u8) -> Option<Self> {
        [Self::P0, Self::P1, Self::P2, Self::P3]
            .get(usize::from(n))
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_in_the_future_is_long_past() {
        assert_eq!((since(10, 15), since(15, 10)), (5, Time::MAX));
        assert!(clock_is_lost(0) && !clock_is_lost(1_800_000_000));
    }

    #[test]
    fn the_training_clock_runs_faster_from_its_start() {
        let t = Training::parse("1000,60").unwrap();
        assert_eq!((t.at(1000.0), t.at(1001.0)), (1000.0, 1060.0));
        for bad in ["", "60", "x,60", "1000,0.5", "1000,500", "-5,10"] {
            assert_eq!(Training::parse(bad), None, "{bad}");
        }
    }
}
