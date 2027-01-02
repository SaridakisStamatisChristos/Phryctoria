//! Turns bits into the two tones of Bell 202 and back: 1200 bit/s in the sound
//! channel of any voice radio, with no change to the radio.

use super::ax25::{bits_of, flags, Framer};
use std::f32::consts::{PI, TAU};

/// Samples each second, which every sound card offers.
pub const RATE: u32 = 48_000;
pub const BAUD: u32 = 1200;
const PER_BIT: usize = (RATE / BAUD) as usize;
const MARK: f32 = 1200.0;
const SPACE: f32 = 2200.0;

/// The sound of several frames in one transmission. `lead_ms` is the time the
/// transmitter needs to come on, and is filled with flags.
pub fn sound(frames: &[Vec<u8>], lead_ms: u32) -> Vec<i16> {
    let mut all = flags((lead_ms * BAUD / 8000).max(1) as usize);
    for f in frames {
        all.extend(bits_of(f));
        all.extend(flags(1));
    }
    all.extend(flags(2));
    let (mut phase, mut tone) = (0f32, MARK);
    let mut out = Vec::with_capacity(all.len() * PER_BIT);
    for bit in all {
        // A zero changes the tone, a one keeps it.
        if !bit {
            tone = MARK + SPACE - tone;
        }
        for _ in 0..PER_BIT {
            phase = (phase + TAU * tone / RATE as f32) % TAU;
            out.push((phase.sin() * 16_000.0) as i16);
        }
    }
    out
}
/// Time on the air of one frame in milliseconds, with its share of the start.
pub fn airtime_ms(frame: &[u8]) -> f64 {
    (bits_of(frame).len() + 8) as f64 * 1000.0 / f64::from(BAUD) + 100.0
}

/// Filtered sound is judged at every fourth sample, which is ten for each bit.
const STEP: usize = 4;
const WINDOW: usize = PER_BIT / STEP;

/// Strength of one tone over the length of a bit, updated with every sample.
struct Tone {
    turn: f32,
    phase: f32,
    past: [[f32; 2]; WINDOW],
    at: usize,
}
impl Tone {
    fn new(hz: f32) -> Self {
        Self {
            turn: TAU * hz * STEP as f32 / RATE as f32,
            phase: 0.0,
            past: [[0.0; 2]; WINDOW],
            at: 0,
        }
    }
    fn push(&mut self, x: f32) -> f32 {
        self.phase = (self.phase + self.turn) % TAU;
        let (s, c) = self.phase.sin_cos();
        self.past[self.at] = [x * c, x * s];
        self.at = (self.at + 1) % WINDOW;
        let sum = self
            .past
            .iter()
            .fold([0.0, 0.0], |a, p| [a[0] + p[0], a[1] + p[1]]);
        sum[0].hypot(sum[1])
    }
}

/// Keeps what lies between the two tones. The limits were chosen by trial, in
/// noise, with `examples/modem_check.rs`: a wider band lets in more noise.
struct Filter {
    taps: Vec<f32>,
    past: Vec<f32>,
    at: usize,
}
impl Filter {
    fn band(low: f32, high: f32, len: usize) -> Self {
        let mid = (len - 1) as f32 / 2.0;
        let sinc = |hz: f32, t: f32| {
            let w = TAU * hz / RATE as f32;
            if t.abs() < 1e-6 {
                w / PI
            } else {
                (w * t).sin() / (PI * t)
            }
        };
        let taps = (0..len)
            .map(|i| {
                let t = i as f32 - mid;
                let window = 0.54 + 0.46 * (PI * t / mid).cos();
                (sinc(high, t) - sinc(low, t)) * window
            })
            .collect();
        Self {
            taps,
            past: vec![0.0; len],
            at: 0,
        }
    }
    fn push(&mut self, x: f32) {
        self.past[self.at] = x;
        self.at = (self.at + 1) % self.past.len();
    }
    fn value(&self) -> f32 {
        let (new, old) = self.past.split_at(self.at);
        old.iter()
            .chain(new)
            .zip(&self.taps)
            .map(|(x, t)| x * t)
            .sum()
    }
}

/// One way of reading the two strengths as bits. Radios raise or lower the high
/// tone, so several listen at once, each with its own weight for it.
struct Slicer {
    weight: f32,
    clock: f32,
    last: bool,
    previous: bool,
    framer: Framer,
}
impl Slicer {
    fn push(&mut self, mark: f32, space: f32) -> Option<Vec<u8>> {
        let now = mark > space * self.weight;
        self.clock += 1.0 / WINDOW as f32;
        if now != self.last {
            // The tone changes half a bit before the best moment to look.
            let off = self.clock - 0.5;
            self.clock -= off * if self.framer.busy() { 0.07 } else { 0.12 };
            self.last = now;
        }
        if self.clock < 1.0 {
            return None;
        }
        self.clock -= 1.0;
        let bit = now == self.previous;
        self.previous = now;
        self.framer.push(bit)
    }
}

/// Hears frames in the sound of a receiver.
pub struct Receiver {
    filter: Filter,
    tones: [Tone; 2],
    slicers: Vec<Slicer>,
    count: usize,
    level: f32,
    recent: std::collections::VecDeque<(u64, Vec<u8>)>,
    time: u64,
}
impl Default for Receiver {
    fn default() -> Self {
        let slicer = |weight| Slicer {
            weight,
            clock: 0.0,
            last: false,
            previous: false,
            framer: Framer::default(),
        };
        Self {
            filter: Filter::band(1000.0, 2400.0, 401),
            tones: [Tone::new(MARK), Tone::new(SPACE)],
            slicers: [0.3, 0.45, 0.67, 1.0, 1.5, 2.2, 3.3].map(slicer).into(),
            count: 0,
            level: 0.0,
            recent: Default::default(),
            time: 0,
        }
    }
}

impl Receiver {
    /// Louder than this, as a share of full scale, and someone is speaking.
    const LOUD: f32 = 0.02;

    /// Frames that end in this piece of sound.
    pub fn hear(&mut self, sound: &[i16]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for s in sound {
            let x = f32::from(*s) / 32_768.0;
            self.level += (x * x - self.level) * 0.001;
            self.filter.push(x);
            self.time += 1;
            self.count += 1;
            if self.count < STEP {
                continue;
            }
            self.count = 0;
            let v = self.filter.value();
            let [mark, space] = &mut self.tones;
            let (m, s) = (mark.push(v), space.push(v));
            for sl in &mut self.slicers {
                let Some(f) = sl.push(m, s) else { continue };
                // The slicers finish the same frame within moments of each other.
                let time = self.time;
                self.recent.retain(|(t, _)| time - t < u64::from(RATE) / 2);
                if !self.recent.iter().any(|(_, r)| *r == f) {
                    self.recent.push_back((time, f.clone()));
                    out.push(f);
                }
            }
        }
        out
    }
    /// Someone else is using the channel. A radio with its squelch open hisses
    /// all the time, so `squelch` says whether silence can be told from use.
    pub fn busy(&self, squelch: bool) -> bool {
        self.slicers.iter().any(|s| s.framer.busy()) || (squelch && self.level.sqrt() > Self::LOUD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radio::ax25::{wrap, Call};

    fn frames(n: u8) -> Vec<Vec<u8>> {
        let from = Call::parse("UNIT1").unwrap();
        (0..n)
            .map(|i| {
                let body: Vec<u8> = (0..176u32)
                    .map(|k| (k * 31 + u32::from(i) * 97 + k * k) as u8)
                    .collect();
                wrap(from, &body)
            })
            .collect()
    }
    /// Gaussian noise from a fixed seed.
    fn noise(seed: u64) -> impl FnMut() -> f32 {
        let mut x = seed;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 40) as f32 / (1u64 << 24) as f32
        };
        move || (-2.0 * (next() + 1e-9).ln()).sqrt() * (TAU * next()).cos()
    }
    /// How many of 20 frames arrive. `lift` above zero strengthens the high tone,
    /// below zero weakens it, as radios do.
    fn heard(lift: f32, hiss: f32, speed: f32) -> usize {
        let (all, mut n) = (frames(20), noise(0x9E37_79B9));
        let clean = sound(&all, 300);
        let (mut last, mut slow) = (0.0, 0.0);
        let bent: Vec<i16> = (0..(clean.len() as f32 / speed) as usize - 1)
            .map(|i| {
                let t = i as f64 * f64::from(speed);
                let (k, f) = (t as usize, t.fract() as f32);
                let x = f32::from(clean[k]) * (1.0 - f) + f32::from(clean[k + 1]) * f;
                slow += (x - slow) * 0.1;
                let y = if lift < 0.0 {
                    slow
                } else {
                    x + (x - last) * lift
                };
                last = x;
                (y * 0.4 + n() * hiss * 6_400.0).clamp(-32_768.0, 32_767.0) as i16
            })
            .collect();
        let got = Receiver::default().hear(&bent);
        assert!(got.iter().all(|f| all.contains(f)), "an invented frame");
        got.len()
    }

    #[test]
    fn a_clean_channel_loses_nothing() {
        assert_eq!(heard(0.0, 0.0, 1.0), 20);
    }
    #[test]
    fn radios_that_bend_the_tones_are_heard() {
        assert_eq!((heard(8.0, 0.2, 1.0), heard(-1.0, 0.2, 1.0)), (20, 20));
    }
    #[test]
    fn sound_cards_that_run_fast_or_slow_are_heard() {
        assert_eq!((heard(0.0, 0.2, 1.002), heard(0.0, 0.2, 0.998)), (20, 20));
    }
    #[test]
    fn noise_is_survived() {
        let n = heard(0.0, 1.0, 1.0);
        assert!(n >= 18, "{n} of 20");
    }
    #[test]
    fn hiss_alone_is_no_message() {
        let mut n = noise(7);
        let hiss: Vec<i16> = (0..RATE * 20).map(|_| (n() * 6_000.0) as i16).collect();
        let mut r = Receiver::default();
        assert!(r.hear(&hiss).is_empty());
        assert!(r.busy(true) && !r.busy(false));
    }
    #[test]
    fn a_frame_takes_the_time_it_is_said_to_take() {
        let f = frames(1);
        let real = sound(&f, 300).len() as f64 * 1000.0 / f64::from(RATE);
        let said = airtime_ms(&f[0]);
        assert!(
            (1800.0..2000.0).contains(&said) && real < said + 300.0,
            "{real} {said}"
        );
    }
}
