//! One field unit: ties storage, alerts, links and mesh together.
//!
//! The node is a plain state machine. It returns frames to transmit and reports
//! to upload, and never touches a socket itself. Slow networks therefore cannot
//! hold it up, and tests can drive many nodes through any failure.

use crate::random::{rng, Rng};
use crate::{
    alert::{self, Alert, AlertError, Verified, CLOCK_SKEW},
    broadcast::{CellBroadcast, MemoryCell, Warning},
    cell5g::Cell5g,
    envelope::{carry, hello, verify_carried, Envelope, Receipt},
    forecast::{Forecast, Forecaster, Job, Risk},
    keys::{Keyring, Revocation, RevocationError},
    links::{Link, LinkManager, Mode, ModeMachine},
    mesh::{self, Airtime, Frame, MsgId, Radio, Reassembler, Seen},
    power::Power,
    radio::{ax25, modem},
    sensors::{Detection, Reading, Sensors, Sighting, View},
    since,
    sos::{Need, Report, ReportId, Source},
    store::{Accepted, Outgoing, Result, Store, StoreError},
    wire::Position,
    Priority, Time,
};
use ed25519_dalek::SigningKey;
use std::collections::{HashMap, VecDeque};
use x25519_dalek::PublicKey;

const ALERT: u8 = 1;
const SOS: u8 = 2;
const RECEIPT: u8 = 3;
const REVOKE: u8 = 4;

/// Frames that fit one repaired block of the VHF modem.
const VHF_MTU: usize = 176;

/// A way for frames to other units: LoRa, or a VHF or UHF voice radio.
struct Bearer {
    link: Link,
    mtu: usize,
    airtime: Airtime,
    queue: VecDeque<(Priority, Frame)>,
}
impl Bearer {
    const QUEUE: usize = 512;
    const BACKLOG: usize = 32;

    fn new(link: Link, mtu: usize, duty_cycle: f64) -> Self {
        Self {
            link,
            mtu,
            airtime: Airtime::new(duty_cycle),
            queue: VecDeque::new(),
        }
    }
    fn has_room(&self) -> bool {
        self.queue.len() <= Self::BACKLOG
    }
    fn add(&mut self, class: Priority, f: Frame) {
        // A slow channel may not have sent the last repetition yet.
        if self
            .queue
            .iter()
            .any(|(_, q)| q.id == f.id && q.index == f.index)
        {
            return;
        }
        if self.queue.len() >= Self::QUEUE {
            // Drop the newest of the lowest class. Reports stay in the outbox.
            let worst = self.queue.iter().enumerate().map(|(i, q)| (q.0, i)).max();
            match worst {
                Some((worst, i)) if worst > class => self.queue.remove(i),
                _ => return,
            };
        }
        let at = self.queue.iter().position(|q| q.0 > class);
        self.queue
            .insert(at.unwrap_or(self.queue.len()), (class, f));
    }
    /// The next frame, if its time on the air stays within the hour's limit.
    fn next(&mut self, ms: impl Fn(&[u8]) -> f64, now: Time) -> Option<(Vec<u8>, f64)> {
        let (class, bytes) = self.queue.front().map(|(c, f)| (*c, f.encode()))?;
        let ms = ms(&bytes);
        if !self.airtime.spend(ms, class, now) {
            return None;
        }
        self.queue.pop_front();
        Some((bytes, ms))
    }
}

pub struct Config {
    pub name: String,
    /// Where the unit stands, for the operator's map.
    pub position: Option<Position>,
    pub mtu: usize,
    pub hops: u8,
    pub duty_cycle: f64,
    pub radio: Radio,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            name: "Unit 1".into(),
            position: None,
            mtu: 200,
            hops: 5,
            duty_cycle: 0.10,
            radio: Radio::default(),
        }
    }
}

/// The unit's own signing key and 112's encryption key.
pub struct Identity {
    pub key: SigningKey,
    pub centre: PublicKey,
}

#[derive(Debug, thiserror::Error)]
pub enum NodeError {
    #[error(transparent)]
    Alert(#[from] AlertError),
    #[error(transparent)]
    Revocation(#[from] RevocationError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("a field team cannot change a national alert")]
    NotAllowed,
}

/// A report ready for 112, to be sent without holding the node.
pub struct Upload {
    /// Links to try, best first.
    pub links: Vec<Link>,
    /// The envelope, signed by this unit.
    pub body: Vec<u8>,
    outgoing: Outgoing,
}

pub struct Node {
    pub cfg: Config,
    pub links: LinkManager,
    pub battery: u8,
    /// Set when an operator typed the battery level, so readings are ignored.
    pub battery_manual: bool,
    pub lte_ok: bool,
    /// The responders' 5G cell, if one is fitted.
    /// The energy manager, if the unit has one.
    pub power: Option<Power>,
    pub cell5g: Option<Cell5g>,
    pub sensors: Sensors,
    /// Forecasts of fire and flood, if the unit has a map of its region.
    pub forecaster: Option<Forecaster>,
    /// A drill: every warning goes out as an exercise, never as the real thing.
    pub training: bool,
    ring: Keyring,
    id: Identity,
    store: Store,
    mode: ModeMachine,
    cell: Box<dyn CellBroadcast>,
    on_air: Vec<Warning>,
    joiner: Reassembler,
    seen: Seen<MsgId>,
    lora: Bearer,
    vhf: Option<Bearer>,
    /// Reports filed per sender in the current window.
    senders: HashMap<u64, (Time, u32)>,
    /// Forecast reports filed so far.
    forecasts: u64,
    /// Pictures of detections, oldest first.
    pictures: VecDeque<(u64, Vec<u8>)>,
    last_alerts: Time,
    last_revocations: Time,
    last_best: Option<Link>,
    last_tick: Time,
}

impl Node {
    /// Reports per sender in ten minutes before the rest are ranked lower.
    const SENDER_LIMIT: u32 = 5;
    /// And before more are refused, so that one phone cannot fill the disk.
    const SENDER_MOST: u32 = 60;
    /// Pictures kept in memory.
    const PICTURES: usize = 24;

    pub fn new(cfg: Config, store: Store, mut ring: Keyring, id: Identity) -> Result<Self> {
        // Checked when they arrived; a revoked issuer does not bring a key back.
        for (target, _) in store.revocations()? {
            ring.revoke(target);
        }
        let lora = Bearer::new(Link::Mesh, cfg.mtu, cfg.duty_cycle);
        Ok(Self {
            cfg,
            links: LinkManager::default(),
            battery: 100,
            battery_manual: false,
            lte_ok: true,
            power: None,
            cell5g: None,
            sensors: Sensors::default(),
            forecaster: None,
            training: false,
            ring,
            id,
            store,
            mode: ModeMachine::default(),
            cell: Box::new(MemoryCell::default()),
            on_air: Vec::new(),
            joiner: Reassembler::default(),
            seen: Seen::new(4096),
            lora,
            vhf: None,
            senders: HashMap::new(),
            forecasts: 0,
            pictures: VecDeque::new(),
            last_alerts: 0,
            last_revocations: 0,
            last_best: None,
            last_tick: 0,
        })
    }
    pub fn with_cell(mut self, cell: Box<dyn CellBroadcast>) -> Self {
        self.cell = cell;
        self
    }
    pub fn store(&self) -> &Store {
        &self.store
    }
    pub fn store_mut(&mut self) -> &mut Store {
        &mut self.store
    }
    pub fn ring(&self) -> &Keyring {
        &self.ring
    }
    pub fn mode(&mut self) -> Mode {
        self.mode.step(self.battery, self.lte_ok, self.links.best())
    }
    pub fn airtime_share(&mut self, now: Time) -> f64 {
        self.lora.airtime.share_used(now)
    }
    /// A VHF or UHF radio is fitted. It may transmit for this share of an hour.
    pub fn fit_vhf(&mut self, duty_cycle: f64) {
        self.vhf = Some(Bearer::new(Link::VhfUhf, VHF_MTU, duty_cycle));
        self.links.set(Link::VhfUhf, true);
    }
    /// Share of the hour's limit that the VHF radio has used.
    pub fn vhf_share(&mut self, now: Time) -> Option<f64> {
        Some(self.vhf.as_mut()?.airtime.share_used(now))
    }
    /// Warnings currently handed to the cell.
    pub fn on_air(&self) -> &[Warning] {
        &self.on_air
    }

    /// Take in a sensor reading. A detection is filed as a report, so it reaches
    /// 112 like any other, also over the mesh. It never starts an alert.
    pub fn feed_sensor(&mut self, r: &Reading, now: Time) -> Result<Option<Detection>> {
        if let Some(f) = &mut self.forecaster {
            // A reading that waited on its way would pass for the present.
            if r.is_fresh(now) {
                f.observe(r, now);
            }
        }
        let Some(d) = self.sensors.feed(r, now) else {
            return Ok(None);
        };
        // Each detection is its own sender, so sensors never count as a prankster.
        self.file_hazard(&d, d.place(), d.line(), u64::MAX - d.id, now)?;
        Ok(Some(d))
    }
    /// A fire that someone reported, by phone or at the unit. It is forecast like
    /// one that sensors found, and goes to 112 like any other report.
    pub fn report_fire(&mut self, s: Sighting, now: Time) -> Result<Detection> {
        let d = self.sensors.report_fire(s, now);
        self.file_hazard(&d, Some(s.at), d.line(), u64::MAX - d.id, now)?;
        Ok(d)
    }
    /// Smoke or heat that a camera has seen for a while. It goes to 112 like any
    /// other report.
    pub fn see(&mut self, v: View, now: Time) -> Result<Option<Detection>> {
        let Some(d) = self.sensors.see(v, now) else {
            return Ok(None);
        };
        self.file_hazard(&d, d.place(), d.line(), u64::MAX - d.id, now)?;
        Ok(Some(d))
    }
    /// Keep what a camera saw, as a JPEG, for the operator of this unit.
    pub fn keep_picture(&mut self, detection: u64, jpeg: Vec<u8>) {
        self.pictures.push_back((detection, jpeg));
        if self.pictures.len() > Self::PICTURES {
            self.pictures.pop_front();
        }
    }
    /// The latest picture of a detection.
    pub fn picture(&self, detection: u64) -> Option<&[u8]> {
        let hit = self.pictures.iter().rev().find(|p| p.0 == detection)?;
        Some(&hit.1)
    }

    fn file_hazard(
        &mut self,
        d: &Detection,
        at: Option<Position>,
        text: String,
        sender: u64,
        now: Time,
    ) -> Result<()> {
        let mut id = [0; 16];
        rng().fill_bytes(&mut id);
        let report = Report {
            id: ReportId(id),
            need: Need::Hazard,
            source: Source::Sensor,
            at: now,
            position: at,
            accuracy_m: 0,
            people: u16::try_from(d.sensors.len()).unwrap_or(u16::MAX),
            injured: 0,
            battery: None,
            text,
        };
        self.accept_report(report, sender, now)?;
        Ok(())
    }

    /// A forecast to compute, if one is due. Run it without holding the node.
    pub fn next_forecast(&mut self, now: Time) -> Option<Job> {
        let f = self.forecaster.as_mut()?;
        f.next(self.sensors.detections(), &self.sensors.evidence(now), now)
    }
    /// Keep a finished forecast, and tell 112 about places it newly names.
    pub fn accept_forecast(&mut self, f: Forecast, now: Time) -> Result<Vec<Risk>> {
        let open = self.sensors.detections();
        let Some(d) = open.iter().find(|d| d.id == f.detection).cloned() else {
            return Ok(Vec::new());
        };
        let Some(own) = &mut self.forecaster else {
            return Ok(Vec::new());
        };
        let fresh = own.keep(f);
        for r in &fresh {
            self.forecasts += 1;
            self.file_hazard(
                &d,
                Some(r.at),
                r.line(now),
                u64::MAX / 2 - self.forecasts,
                now,
            )?;
        }
        Ok(fresh)
    }

    // ---- signed orders ----

    /// Check, store, broadcast and relay a signed alert from any source.
    pub fn accept_alert(
        &mut self,
        signed: &[u8],
        now: Time,
    ) -> std::result::Result<Accepted, NodeError> {
        let v = alert::verify(signed, &self.ring, now)?;
        let outcome = self.store.add_alert(&v, now)?;
        match outcome {
            Accepted::New => {
                self.refresh_cell(now)?;
                self.send(ALERT, v.signed(), Priority::P0);
            }
            Accepted::Refused => return Err(NodeError::NotAllowed),
            Accepted::Duplicate => {}
        }
        Ok(outcome)
    }

    /// Stop trusting a key, on this unit and on every unit the mesh reaches.
    pub fn accept_revocation(
        &mut self,
        signed: &[u8],
        now: Time,
    ) -> std::result::Result<Accepted, NodeError> {
        let r = Revocation::verify(signed, &self.ring)?;
        let outcome = self.store.add_revocation(r.target, signed)?;
        if outcome == Accepted::New {
            self.ring.revoke(r.target);
            self.refresh_cell(now)?;
            self.send(REVOKE, signed, Priority::P0);
        }
        Ok(outcome)
    }

    /// Alerts that are valid now. Each is verified again, so a key revoked after
    /// an alert arrived also takes that alert off the air.
    pub fn live_alerts(&self, now: Time) -> Result<Vec<Alert>> {
        Ok(self
            .verified_live(now)?
            .into_iter()
            .map(|v| v.alert().clone())
            .collect())
    }
    fn verified_live(&self, now: Time) -> Result<Vec<Verified>> {
        let raw = self.store.live_alerts(now)?;
        Ok(raw
            .iter()
            .filter_map(|b| alert::verify(b, &self.ring, now).ok())
            .collect())
    }

    /// Bring the cell in line with the live alerts.
    fn refresh_cell(&mut self, now: Time) -> Result<()> {
        let want: Vec<Warning> = match self.lte_ok {
            true => {
                let live = self.verified_live(now)?;
                live.iter()
                    .map(|v| Warning::new(v, self.training))
                    .collect()
            }
            false => Vec::new(),
        };
        for w in &self.on_air {
            if !want.iter().any(|x| x.alert_id == w.alert_id) {
                self.cell.stop(w.alert_id);
            }
        }
        for w in &want {
            if !self.on_air.contains(w) {
                self.cell.show(w.clone());
            }
        }
        self.on_air = want;
        Ok(())
    }

    // ---- reports ----

    /// Accept a report from a person. Refused only if its sender floods the unit.
    /// `sender` is an opaque, short-lived number.
    pub fn accept_report(&mut self, r: Report, sender: u64, now: Time) -> Result<Accepted> {
        let r = r.normalise(now);
        if self.store.report(r.id)?.is_some() {
            return Ok(Accepted::Duplicate);
        }
        if self.senders.len() > 10_000 {
            self.senders.retain(|_, (t, _)| since(*t, now) < 600);
        }
        let s = self.senders.entry(sender).or_insert((now, 0));
        if since(s.0, now) >= 600 {
            *s = (now, 0);
        }
        s.1 = s.1.saturating_add(1);
        if s.1 > Self::SENDER_MOST {
            return Ok(Accepted::Refused);
        }
        let doubtful = s.1 > Self::SENDER_LIMIT;
        let sealed = Envelope::seal(&r, &self.id.centre);
        self.store.add_report(&r, Some(&sealed), doubtful, now)
    }

    /// The next report to upload over a direct link, if there is one.
    pub fn next_upload(&mut self, now: Time) -> Result<Option<Upload>> {
        let links = self.links.direct();
        if links.is_empty() {
            return Ok(None);
        }
        let Some(outgoing) = self.store.next_due(now)? else {
            return Ok(None);
        };
        // Hold it back while it is on its way; success removes it for good.
        self.store.defer(&outgoing, now)?;
        Ok(Some(Upload {
            links,
            body: carry(&outgoing.envelope, &self.id.key, now),
            outgoing,
        }))
    }

    /// The result of an upload, or none if no link carried it. Only a receipt
    /// signed by 112 counts as success.
    pub fn uploaded(&mut self, u: &Upload, receipt: Option<Vec<u8>>, now: Time) -> Result<bool> {
        let fresh = match receipt {
            Some(r) => self.accept_receipt(&r, now)?,
            None => false,
        };
        Ok(fresh || self.store.receipt(u.outgoing.envelope.tag)?.is_some())
    }

    /// Check and apply a receipt, and pass it on. False if it is not genuine or
    /// not new, or concerns a report that never came through here.
    pub fn accept_receipt(&mut self, signed: &[u8], now: Time) -> Result<bool> {
        let Ok(r) = Receipt::verify(signed, &self.ring) else {
            return Ok(false);
        };
        if !self.store.knows(r.tag)? || self.store.add_receipt(&r, signed, now)? != Accepted::New {
            return Ok(false);
        }
        self.send(RECEIPT, signed, Priority::P1);
        Ok(true)
    }

    /// Credentials for asking 112 for news.
    pub fn hello(&self, now: Time) -> Vec<u8> {
        hello(&self.id.key, now)
    }

    // ---- mesh ----

    fn send(&mut self, tag: u8, payload: &[u8], class: Priority) {
        self.transmit(&[&[tag], payload].concat(), class, self.cfg.hops);
    }
    fn transmit(&mut self, msg: &[u8], class: Priority, hops: u8) {
        self.seen.insert(mesh::msg_id(msg));
        for b in std::iter::once(&mut self.lora).chain(&mut self.vhf) {
            // Reports come round again, so they wait for a free channel. An alert
            // does not wait.
            if class == Priority::P0 || b.has_room() {
                for f in mesh::split(msg, b.mtu, hops).unwrap_or_default() {
                    b.add(class, f);
                }
            }
        }
    }
    /// A radio that works can take another report.
    fn has_room(&self) -> bool {
        std::iter::once(&self.lora)
            .chain(&self.vhf)
            .any(|b| self.links.is_up(b.link) && b.has_room())
    }

    /// Forget queued frames, for a unit with no mesh radio fitted.
    pub fn clear_radio(&mut self) {
        self.lora.queue.clear();
    }

    /// The next frame the LoRa radio may send, within the airtime limit.
    pub fn next_frame(&mut self, now: Time) -> Option<Vec<u8>> {
        let radio = self.cfg.radio;
        let next = self.lora.next(|b| radio.airtime_ms(b.len()), now);
        next.map(|(bytes, _)| bytes)
    }
    /// Frames for one transmission of the VHF radio, no longer than about
    /// `most_ms`, so that others get their turn on the channel.
    pub fn next_vhf(&mut self, most_ms: f64, now: Time) -> Vec<Vec<u8>> {
        let up = self.links.is_up(Link::VhfUhf);
        let Some(b) = &mut self.vhf else {
            return Vec::new();
        };
        if !up {
            b.queue.clear();
            return Vec::new();
        }
        let on_air = |f: &[u8]| modem::airtime_ms(&ax25::wrap(ax25::GROUP, f));
        let (mut out, mut total) = (Vec::new(), 0.0);
        while total < most_ms {
            let Some((f, ms)) = b.next(on_air, now) else {
                break;
            };
            out.push(f);
            total += ms;
        }
        out
    }

    /// Handle a frame from the radio. Bad frames are ignored.
    ///
    /// A message is passed on only after it is complete and has proved genuine,
    /// so every hop checks it and a forged message never spreads.
    pub fn on_frame(&mut self, bytes: &[u8], now: Time) -> Result<()> {
        let Ok(f) = Frame::decode(bytes) else {
            return Ok(());
        };
        if self.seen.contains(&f.id) {
            return Ok(());
        }
        let Some(msg) = self.joiner.push(&f, now) else {
            return Ok(());
        };
        let Some((&tag, body)) = msg.split_first() else {
            return Ok(());
        };
        let class = match tag {
            ALERT => {
                let Ok(v) = alert::verify(body, &self.ring, now) else {
                    return Ok(());
                };
                if self.store.add_alert(&v, now)? != Accepted::New {
                    return Ok(());
                }
                self.refresh_cell(now)?;
                Priority::P0
            }
            REVOKE => {
                let Ok(r) = Revocation::verify(body, &self.ring) else {
                    return Ok(());
                };
                if self.store.add_revocation(r.target, body)? != Accepted::New {
                    return Ok(());
                }
                self.ring.revoke(r.target);
                self.refresh_cell(now)?;
                Priority::P0
            }
            SOS => {
                let Ok((_, e)) = verify_carried(body, &self.ring, now) else {
                    return Ok(());
                };
                self.seen.insert(f.id);
                if let Some(r) = self.store.receipt(e.tag)? {
                    // 112 has it already and the news got lost: tell them again.
                    self.send(RECEIPT, &r, Priority::P1);
                    return Ok(());
                }
                // Only a unit that can reach 112 takes the report over. The rest
                // pass it on, which saves airtime.
                if self.links.best_direct().is_some() {
                    self.store.add_carried(&e, now)?;
                    return Ok(());
                }
                e.class
            }
            RECEIPT => {
                let Ok(r) = Receipt::verify(body, &self.ring) else {
                    return Ok(());
                };
                if self.store.add_receipt(&r, body, now)? != Accepted::New {
                    return Ok(());
                }
                Priority::P1
            }
            _ => return Ok(()),
        };
        self.seen.insert(f.id);
        // The hop count is not signed, so it never counts for more than our own.
        if let Some(hops) = f.hops_left.min(self.cfg.hops).checked_sub(1) {
            self.transmit(&msg, class, hops);
        }
        Ok(())
    }

    /// Regular work: expire alerts, repeat orders for units that joined late and
    /// offer waiting reports to the mesh. Call about once a second.
    pub fn tick(&mut self, now: Time) -> Result<()> {
        if now + CLOCK_SKEW < self.last_tick {
            let by = self.last_tick - now;
            self.store
                .record("unit", &format!("clock set back by {by} s"), now)?;
            if let Some(f) = &mut self.forecaster {
                f.forget();
            }
        }
        self.last_tick = now;
        self.refresh_cell(now)?;
        if since(self.last_alerts, now) >= 60 {
            self.last_alerts = now;
            for a in self.store.alerts_to_relay(now)? {
                self.send(ALERT, &a, Priority::P0);
            }
            for r in self.store.answers_to_repeat(now.saturating_sub(900), 4)? {
                self.send(RECEIPT, &r, Priority::P2);
            }
        }
        if since(self.last_revocations, now) >= 300 {
            self.last_revocations = now;
            for s in self.store.unqueued()? {
                let sealed = Envelope::seal(&s.report, &self.id.centre);
                self.store.requeue(&sealed, s.doubtful, now)?;
            }
            for (_, r) in self.store.revocations()? {
                self.send(REVOKE, &r, Priority::P2);
            }
        }
        let best = self.links.best();
        if best != self.last_best && best.is_some() {
            self.store.retry_all(now)?;
        }
        self.last_best = best;
        while best.is_some_and(|l| !l.is_direct()) && self.has_room() {
            let Some(o) = self.store.next_due(now)? else {
                break;
            };
            let msg = carry(&o.envelope, &self.id.key, now);
            self.send(SOS, &msg, o.envelope.class);
            self.store.defer(&o, now)?;
        }
        Ok(())
    }
}
