//! Low-bandwidth mesh: splitting, reassembly, flooding and airtime budget.

use crate::{
    since,
    wire::{Reader, WireError},
    Priority, Time,
};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};

pub const HEADER: usize = 12;
const MAGIC: u8 = 0xB7;
const MAX_PARTS: usize = 16;
pub type MsgId = [u8; 8];

pub fn msg_id(payload: &[u8]) -> MsgId {
    let d = Sha256::digest(payload);
    let mut id = [0; 8];
    id.copy_from_slice(&d[..8]);
    id
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub id: MsgId,
    pub index: u8,
    pub total: u8,
    pub hops_left: u8,
    pub body: Vec<u8>,
}

impl Frame {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(HEADER + self.body.len());
        b.push(MAGIC);
        b.extend(self.id);
        b.extend([self.index, self.total, self.hops_left]);
        b.extend(&self.body);
        b
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, WireError> {
        let mut r = Reader::new(bytes);
        if r.u8()? != MAGIC {
            return Err(WireError::Invalid("frame header"));
        }
        let (id, index, total, hops_left) = (r.array()?, r.u8()?, r.u8()?, r.u8()?);
        let body = r.take(r.rest())?.to_vec();
        if total == 0 || usize::from(total) > MAX_PARTS || index >= total || body.is_empty() {
            return Err(WireError::Invalid("fragment"));
        }
        Ok(Self {
            id,
            index,
            total,
            hops_left,
            body,
        })
    }
}

/// Split a payload into frames no longer than `mtu` bytes.
pub fn split(payload: &[u8], mtu: usize, hops: u8) -> Result<Vec<Frame>, WireError> {
    let room = mtu
        .checked_sub(HEADER)
        .filter(|r| *r > 0)
        .ok_or(WireError::Invalid("frame size"))?;
    let total = payload.len().div_ceil(room);
    if total == 0 || total > MAX_PARTS {
        return Err(WireError::Invalid("payload size"));
    }
    let id = msg_id(payload);
    Ok(payload
        .chunks(room)
        .enumerate()
        .map(|(i, c)| Frame {
            id,
            index: i as u8,
            total: total as u8,
            hops_left: hops,
            body: c.to_vec(),
        })
        .collect())
}

struct Partial {
    parts: Vec<Option<Vec<u8>>>,
    since: Time,
}

/// Joins fragments. Memory is bounded, and the content hash is checked, so a
/// corrupt or hostile fragment costs a retransmission and nothing more.
#[derive(Default)]
pub struct Reassembler {
    /// LoRa and VHF cut the same message into different numbers of pieces.
    partial: HashMap<(MsgId, u8), Partial>,
}

impl Reassembler {
    const LIMIT: usize = 64;
    const TIMEOUT: Time = 120;

    pub fn push(&mut self, f: &Frame, now: Time) -> Option<Vec<u8>> {
        self.partial
            .retain(|_, p| since(p.since, now) < Self::TIMEOUT);
        let key = (f.id, f.total);
        if !self.partial.contains_key(&key) && self.partial.len() >= Self::LIMIT {
            let oldest = self
                .partial
                .iter()
                .min_by_key(|(_, p)| p.since)
                .map(|(k, _)| *k)?;
            self.partial.remove(&oldest);
        }
        let total = usize::from(f.total);
        let p = self.partial.entry(key).or_insert_with(|| Partial {
            parts: vec![None; total],
            since: now,
        });
        *p.parts.get_mut(usize::from(f.index))? = Some(f.body.clone());
        if p.parts.iter().any(Option::is_none) {
            return None;
        }
        let whole: Vec<u8> = self
            .partial
            .remove(&key)?
            .parts
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        (msg_id(&whole) == f.id).then_some(whole)
    }
    pub fn pending(&self) -> usize {
        self.partial.len()
    }
}

/// Remembers recent keys so that flooding stops. Oldest entries leave first.
pub struct Seen<K> {
    order: VecDeque<K>,
    set: std::collections::HashSet<K>,
    cap: usize,
}
impl<K: Clone + Eq + std::hash::Hash> Seen<K> {
    pub fn new(cap: usize) -> Self {
        Self {
            order: VecDeque::new(),
            set: Default::default(),
            cap,
        }
    }
    /// True the first time a key is seen.
    pub fn insert(&mut self, k: K) -> bool {
        if !self.set.insert(k.clone()) {
            return false;
        }
        self.order.push_back(k);
        if self.order.len() > self.cap {
            if let Some(old) = self.order.pop_front() {
                self.set.remove(&old);
            }
        }
        true
    }
    pub fn contains(&self, k: &K) -> bool {
        self.set.contains(k)
    }
}

/// LoRa modulation settings.
#[derive(Debug, Clone, Copy)]
pub struct Radio {
    pub spreading: u32,
    pub bandwidth_hz: u32,
    /// 1 means coding rate 4/5, 4 means 4/8.
    pub coding: u32,
    pub preamble: u32,
}
impl Default for Radio {
    fn default() -> Self {
        Self {
            spreading: 9,
            bandwidth_hz: 125_000,
            coding: 1,
            preamble: 8,
        }
    }
}
impl Radio {
    /// Time on air in milliseconds, from the Semtech SX127x datasheet formula
    /// (explicit header, CRC on).
    pub fn airtime_ms(&self, len: usize) -> f64 {
        let sf = f64::from(self.spreading);
        let symbol = 2f64.powf(sf) / f64::from(self.bandwidth_hz) * 1000.0;
        let low_rate = if symbol > 16.0 { 1.0 } else { 0.0 };
        let bits = 8.0 * len as f64 - 4.0 * sf + 28.0 + 16.0;
        let blocks = (bits / (4.0 * (sf - 2.0 * low_rate))).ceil().max(0.0);
        let payload = 8.0 + blocks * f64::from(self.coding + 4);
        (f64::from(self.preamble) + 4.25 + payload) * symbol
    }
}

/// Rolling one-hour transmit budget. A fifth is held back for official alerts.
pub struct Airtime {
    log: VecDeque<(Time, f64)>,
    budget_ms: f64,
}
impl Airtime {
    const WINDOW: Time = 3600;
    const RESERVE: f64 = 0.2;

    pub fn new(duty_cycle: f64) -> Self {
        Self {
            log: VecDeque::new(),
            budget_ms: duty_cycle * Self::WINDOW as f64 * 1000.0,
        }
    }
    pub fn used_ms(&mut self, now: Time) -> f64 {
        // After a clock was set back, count from now: the law limits real hours.
        for (t, _) in self.log.iter_mut().rev().take_while(|(t, _)| *t > now) {
            *t = now;
        }
        while self
            .log
            .front()
            .is_some_and(|(t, _)| t + Self::WINDOW <= now)
        {
            self.log.pop_front();
        }
        self.log.iter().map(|(_, ms)| ms).sum()
    }
    /// Record a transmission if the budget allows it for this class.
    pub fn spend(&mut self, ms: f64, class: Priority, now: Time) -> bool {
        let limit = match class {
            Priority::P0 => self.budget_ms,
            _ => self.budget_ms * (1.0 - Self::RESERVE),
        };
        if self.used_ms(now) + ms > limit {
            return false;
        }
        self.log.push_back((now, ms));
        true
    }
    pub fn share_used(&mut self, now: Time) -> f64 {
        self.used_ms(now) / self.budget_ms
    }
}
