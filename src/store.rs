//! Durable storage. A report is on disk, together with its outbox entry, before
//! the sender is told it was received.

use crate::{
    alert::{Kind, Verified},
    envelope::{Envelope, Outcome, Receipt, Tag},
    keys::KeyId,
    sos::{Need, Report, ReportId},
    wire::{Position, WireError},
    Priority, Time,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("storage: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("the database has format {0}, which this version cannot read; start with an empty data folder")]
    Version(i64),
    #[error("storage: {0}")]
    File(#[from] std::io::Error),
    #[error("stored message is damaged: {0}")]
    Wire(#[from] WireError),
    #[error("stored report cannot be read: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// On this unit's disk.
    Received,
    /// Accepted by 112.
    Delivered,
    /// A person confirmed it.
    Answered,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoredReport {
    #[serde(flatten)]
    pub report: Report,
    pub priority: Priority,
    pub state: State,
    pub received: Time,
    pub delivered: Option<Time>,
    pub answered: Option<Time>,
    pub answered_by: Option<String>,
    pub note: Option<String>,
    /// Ranked lower because one sender filed many reports. Never dropped.
    pub doubtful: bool,
    /// An earlier report that looks like the same incident.
    pub group: Option<ReportId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Accepted {
    New,
    Duplicate,
    /// Correctly signed, but not allowed to change the alert it names.
    Refused,
}

#[derive(Debug, Clone)]
pub struct Outgoing {
    pub seq: i64,
    pub envelope: Envelope,
}

pub struct Store(Connection);

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS alerts(
  id INTEGER PRIMARY KEY, kind INTEGER NOT NULL, refs INTEGER NOT NULL,
  authority INTEGER NOT NULL, starts INTEGER NOT NULL, expires INTEGER NOT NULL,
  received INTEGER NOT NULL, signed BLOB NOT NULL, stopped INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS alerts_refs ON alerts(refs);
CREATE TABLE IF NOT EXISTS reports(
  id TEXT PRIMARY KEY, tag BLOB NOT NULL UNIQUE, body TEXT NOT NULL, priority INTEGER NOT NULL,
  need INTEGER NOT NULL, lat INTEGER, lon INTEGER, received INTEGER NOT NULL, delivered INTEGER,
  answered INTEGER, answered_by TEXT, note TEXT, doubtful INTEGER NOT NULL, grp TEXT) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS reports_recent ON reports(received);
CREATE TABLE IF NOT EXISTS outbox(
  seq INTEGER PRIMARY KEY AUTOINCREMENT, tag BLOB NOT NULL UNIQUE, envelope BLOB NOT NULL,
  priority INTEGER NOT NULL, doubtful INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0,
  due INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS outbox_order ON outbox(priority, doubtful, seq);
CREATE TABLE IF NOT EXISTS receipts(
  seq INTEGER PRIMARY KEY AUTOINCREMENT, tag BLOB NOT NULL, outcome INTEGER NOT NULL,
  signed BLOB NOT NULL, received INTEGER NOT NULL, repeats INTEGER NOT NULL DEFAULT 0,
  UNIQUE(tag, outcome));
CREATE TABLE IF NOT EXISTS revocations(target BLOB PRIMARY KEY, signed BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS meta(name TEXT PRIMARY KEY, value INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS audit(
  seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, who TEXT NOT NULL, action TEXT NOT NULL);";
const VERSION: i64 = 2;
/// Longest wait between two attempts to send a report.
const LONGEST_WAIT: Time = 300;
/// Class of queued entries that cannot be read. They are kept, but never sent.
const DAMAGED: i64 = 9;
/// What is worth saving from a damaged database, most important first.
const TABLES: [&str; 7] = [
    "revocations",
    "outbox",
    "reports",
    "alerts",
    "receipts",
    "meta",
    "audit",
];

fn class(n: i64) -> Priority {
    u8::try_from(n)
        .ok()
        .and_then(Priority::from_u8)
        .unwrap_or(Priority::P3)
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }
    /// Open the database, or start a new one if it is damaged. A unit that cannot
    /// start warns nobody. The damaged file is kept, and every entry that can
    /// still be read moves over. Returns where the damaged file went.
    pub fn open_or_set_aside(path: &Path, now: Time) -> Result<(Self, Option<PathBuf>)> {
        use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        let sound = Self::open(path).and_then(|s| {
            let verdict: String = s.0.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
            Ok((s, verdict == "ok"))
        });
        match sound {
            Ok((s, true)) => return Ok((s, None)),
            Ok((_, false)) => {}
            Err(StoreError::Sql(e))
                if matches!(e.sqlite_error_code(), Some(DatabaseCorrupt | NotADatabase)) => {}
            Err(e) => return Err(e),
        }
        let with = |base: &Path, end: &str| {
            let mut name = base.as_os_str().to_owned();
            name.push(end);
            PathBuf::from(name)
        };
        let aside = with(path, &format!(".damaged-{now}"));
        std::fs::rename(path, &aside)?;
        // The log belongs to the old file and would spoil the new one.
        for end in ["-wal", "-shm"] {
            match std::fs::rename(with(path, end), with(&aside, end)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        let mut new = Self::open(path)?;
        let saved = new.salvage(&aside).unwrap_or(0);
        new.record(
            "unit",
            &format!("database was damaged; {saved} entries saved"),
            now,
        )?;
        Ok((new, Some(aside)))
    }

    /// Copy every row that can still be read, from both ends of each table,
    /// because reading stops at a damaged page.
    fn salvage(&mut self, old: &Path) -> Result<usize> {
        let old = Connection::open(old)?;
        let tx = self.0.transaction()?;
        let mut saved = 0;
        for table in TABLES {
            for order in ["ASC", "DESC"] {
                // Column 1 is the key of every table.
                let Ok(mut q) = old.prepare(&format!("SELECT * FROM {table} ORDER BY 1 {order}"))
                else {
                    continue;
                };
                let n = q.column_count();
                let marks = vec!["?"; n].join(",");
                let mut put =
                    tx.prepare(&format!("INSERT OR IGNORE INTO {table} VALUES({marks})"))?;
                let Ok(mut rows) = q.query([]) else { continue };
                while let Ok(Some(row)) = rows.next() {
                    let values: rusqlite::Result<Vec<rusqlite::types::Value>> =
                        (0..n).map(|i| row.get(i)).collect();
                    let Ok(values) = values else { break };
                    saved += put.execute(rusqlite::params_from_iter(values)).unwrap_or(0);
                }
            }
        }
        tx.commit()?;
        Ok(saved)
    }

    fn init(c: Connection) -> Result<Self> {
        // FULL makes every commit wait for the disk, so an acknowledged report
        // is meant to survive a power cut as well as a crash.
        c.pragma_update(None, "journal_mode", "WAL")?;
        c.pragma_update(None, "synchronous", "FULL")?;
        c.pragma_update(None, "foreign_keys", true)?;
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        let found: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if found != 0 && found != VERSION {
            return Err(StoreError::Version(found));
        }
        c.execute_batch(SCHEMA)?;
        c.pragma_update(None, "user_version", VERSION)?;
        Ok(Self(c))
    }

    // ---- alerts ----

    /// Store a verified alert. The identifier doubles as replay protection.
    ///
    /// Alerts may arrive in any order over the mesh, so a cancellation that comes
    /// before its alert is kept and applied when the alert turns up.
    pub fn add_alert(&mut self, v: &Verified, now: Time) -> Result<Accepted> {
        let a = v.alert();
        let authority = v.authority() as i64;
        let tx = self.0.transaction()?;
        let known: Option<i64> = tx
            .query_row("SELECT 1 FROM alerts WHERE id=?1", [a.id as i64], |r| {
                r.get(0)
            })
            .optional()?;
        if known.is_some() {
            return Ok(Accepted::Duplicate);
        }
        if a.refs != 0 {
            let target: Option<i64> = tx
                .query_row(
                    "SELECT authority FROM alerts WHERE id=?1",
                    [a.refs as i64],
                    |r| r.get(0),
                )
                .optional()?;
            // A field team cannot withdraw or rewrite a national alert.
            if target.is_some_and(|t| t > authority) {
                return Ok(Accepted::Refused);
            }
        }
        // Replaced or cancelled directly by something that arrived earlier?
        let replaced: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM alerts WHERE refs=?1 AND authority>=?2)",
            params![a.id as i64, authority],
            |r| r.get(0),
        )?;
        // Does any alert in the chain it follows have a cancellation?
        let ended: bool = tx.query_row(
            "WITH RECURSIVE up(id) AS (SELECT ?1 UNION SELECT a.refs FROM alerts a JOIN up ON a.id=up.id WHERE a.refs<>0)
             SELECT EXISTS(SELECT 1 FROM alerts c JOIN up ON c.refs=up.id WHERE c.kind=?2 AND c.authority>=?3)",
            params![a.refs as i64, Kind::Cancel as i64, authority],
            |r| r.get(0),
        )?;
        let cancelled_itself: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM alerts WHERE refs=?1 AND kind=?2 AND authority>=?3)",
            params![a.id as i64, Kind::Cancel as i64, authority],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO alerts(id,kind,refs,authority,starts,expires,received,signed,stopped)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                a.id as i64,
                a.kind as i64,
                a.refs as i64,
                authority,
                a.starts,
                a.expires,
                now,
                v.signed(),
                replaced || ended
            ],
        )?;
        if a.refs != 0 {
            tx.execute(
                "UPDATE alerts SET stopped=1 WHERE id=?1 AND authority<=?2",
                params![a.refs as i64, authority],
            )?;
        }
        // A cancellation ends the whole thread, including later updates.
        let root = if a.kind == Kind::Cancel {
            Some(a.refs)
        } else {
            (ended || cancelled_itself).then_some(a.id)
        };
        if let Some(root) = root {
            tx.execute(
                "WITH RECURSIVE down(id) AS (SELECT ?1 UNION SELECT a.id FROM alerts a JOIN down ON a.refs=down.id WHERE a.kind<>?2)
                 UPDATE alerts SET stopped=1 WHERE id IN down AND authority<=?3",
                params![root as i64, Kind::Cancel as i64, authority],
            )?;
        }
        tx.commit()?;
        Ok(Accepted::New)
    }

    /// Signed bytes of every alert that should be on air.
    pub fn live_alerts(&self, now: Time) -> Result<Vec<Vec<u8>>> {
        let mut q = self.0.prepare(
            "SELECT signed FROM alerts WHERE stopped=0 AND kind<>?1 AND starts<=?2 AND expires>?2 ORDER BY received DESC, id DESC",
        )?;
        let rows = q.query_map(params![Kind::Cancel as i64, now], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Everything still worth repeating to units that join late.
    pub fn alerts_to_relay(&self, now: Time) -> Result<Vec<Vec<u8>>> {
        let mut q = self
            .0
            .prepare("SELECT signed FROM alerts WHERE expires>?1 AND (stopped=0 OR kind=?2) ORDER BY received")?;
        let rows = q.query_map(params![now, Kind::Cancel as i64], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---- reports ----

    /// Store a report and queue its envelope, in one transaction. Safe to repeat.
    /// The 112 centre passes no envelope, because nothing is left to send.
    pub fn add_report(
        &mut self,
        r: &Report,
        send: Option<&Envelope>,
        doubtful: bool,
        now: Time,
    ) -> Result<Accepted> {
        let group = self.find_group(r, now)?;
        let (tag, prio) = (Tag::of(r.id), r.priority() as i64);
        let tx = self.0.transaction()?;
        let added = tx.execute(
            "INSERT INTO reports(id,tag,body,priority,need,lat,lon,received,delivered,doubtful,grp)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) ON CONFLICT DO NOTHING",
            params![
                r.id.to_string(),
                tag.0,
                serde_json::to_string(r)?,
                prio,
                r.need as i64,
                r.position.map(|p| p.lat_e6),
                r.position.map(|p| p.lon_e6),
                now,
                send.is_none().then_some(now),
                doubtful,
                group.map(|g| g.to_string()),
            ],
        )?;
        if added == 0 {
            return Ok(Accepted::Duplicate);
        }
        if let Some(e) = send {
            Self::enqueue(&tx, e, doubtful, now)?;
        }
        tx.commit()?;
        Ok(Accepted::New)
    }
    fn enqueue(c: &Connection, e: &Envelope, doubtful: bool, now: Time) -> Result<usize> {
        Ok(c.execute(
            "INSERT INTO outbox(tag,envelope,priority,doubtful,due) VALUES(?1,?2,?3,?4,?5) ON CONFLICT DO NOTHING",
            params![e.tag.0, e.bytes(), e.class as i64, doubtful, now],
        )?)
    }
    /// Reports filed here that 112 has not confirmed and that no longer wait to be
    /// sent, because their entry in the queue was damaged or lost.
    pub fn unqueued(&self) -> Result<Vec<StoredReport>> {
        self.select(
            "WHERE delivered IS NULL AND NOT EXISTS
             (SELECT 1 FROM outbox o WHERE o.tag=reports.tag AND o.priority<?1)",
            params![DAMAGED],
        )
    }
    /// Queue a report again, in place of an entry that cannot be read.
    pub fn requeue(&mut self, e: &Envelope, doubtful: bool, now: Time) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute("DELETE FROM outbox WHERE tag=?1", [e.tag.0])?;
        Self::enqueue(&tx, e, doubtful, now)?;
        Ok(tx.commit()?)
    }
    /// Take over a report filed on another unit. Its content stays encrypted.
    pub fn add_carried(&mut self, e: &Envelope, now: Time) -> Result<Accepted> {
        Ok(if Self::enqueue(&self.0, e, false, now)? > 0 {
            Accepted::New
        } else {
            Accepted::Duplicate
        })
    }

    /// Same need, within 50 m and 15 minutes: probably the same incident.
    fn find_group(&self, r: &Report, now: Time) -> Result<Option<ReportId>> {
        let Some(p) = r.position else { return Ok(None) };
        // The box is generous in longitude; the exact distance decides.
        let mut q = self.0.prepare_cached(
            "SELECT id, lat, lon, grp FROM reports WHERE received>=?1 AND need=?2 AND id<>?3
             AND lat BETWEEN ?4 AND ?5 AND lon BETWEEN ?6 AND ?7 ORDER BY received LIMIT 200",
        )?;
        let (dlat, dlon) = (500, 2000);
        let mut rows = q.query(params![
            now.saturating_sub(900),
            r.need as i64,
            r.id.to_string(),
            p.lat_e6 - dlat,
            p.lat_e6 + dlat,
            p.lon_e6 - dlon,
            p.lon_e6 + dlon
        ])?;
        while let Some(row) = rows.next()? {
            let other = Position {
                lat_e6: row.get(1)?,
                lon_e6: row.get(2)?,
            };
            if p.distance_m(other) <= 50.0 {
                let root: Option<String> = row.get(3)?;
                let id: String = row.get(0)?;
                return Ok(ReportId::parse(&root.unwrap_or(id)));
            }
        }
        Ok(None)
    }

    pub fn report(&self, id: ReportId) -> Result<Option<StoredReport>> {
        Ok(self.select("WHERE id=?1", params![id.to_string()])?.pop())
    }
    /// Open reports first, most urgent first.
    pub fn reports(&self, limit: usize) -> Result<Vec<StoredReport>> {
        self.select(
            "ORDER BY answered IS NOT NULL, priority, doubtful, received LIMIT ?1",
            params![limit as i64],
        )
    }
    fn select(&self, tail: &str, args: impl rusqlite::Params) -> Result<Vec<StoredReport>> {
        let sql = format!(
            "SELECT body,priority,received,delivered,answered,answered_by,note,doubtful,grp FROM reports {tail}"
        );
        let mut q = self.0.prepare_cached(&sql)?;
        let mut rows = q.query(args)?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            // One damaged report must not hide all the others.
            let Ok(report) = serde_json::from_str(&r.get::<_, String>(0)?) else {
                continue;
            };
            let (delivered, answered): (Option<Time>, Option<Time>) = (r.get(3)?, r.get(4)?);
            out.push(StoredReport {
                report,
                priority: class(r.get(1)?),
                state: match (delivered, answered) {
                    (_, Some(_)) => State::Answered,
                    (Some(_), _) => State::Delivered,
                    _ => State::Received,
                },
                received: r.get(2)?,
                delivered,
                answered,
                answered_by: r.get(5)?,
                note: r.get(6)?,
                doubtful: r.get(7)?,
                group: r
                    .get::<_, Option<String>>(8)?
                    .and_then(|s| ReportId::parse(&s)),
            });
        }
        Ok(out)
    }

    /// Apply a receipt already checked against 112's key. The report leaves the
    /// queue, and if it was filed here its state changes too.
    pub fn add_receipt(&mut self, r: &Receipt, signed: &[u8], now: Time) -> Result<Accepted> {
        let tx = self.0.transaction()?;
        let fresh = tx.execute(
            "INSERT INTO receipts(tag,outcome,signed,received) VALUES(?1,?2,?3,?4) ON CONFLICT DO NOTHING",
            params![r.tag.0, r.outcome as i64, signed, now],
        )?;
        tx.execute("DELETE FROM outbox WHERE tag=?1", [r.tag.0])?;
        let id: Option<String> = tx
            .query_row("SELECT id FROM reports WHERE tag=?1", [r.tag.0], |r| {
                r.get(0)
            })
            .optional()?;
        if let Some(id) = id {
            tx.execute(
                "UPDATE reports SET delivered=?2 WHERE id=?1 AND delivered IS NULL",
                params![id, r.at],
            )?;
            if r.outcome == Outcome::Answered {
                let note = ReportId::parse(&id).and_then(|i| r.note(i));
                tx.execute(
                    "UPDATE reports SET answered=?2, answered_by='112', note=?3 WHERE id=?1 AND answered IS NULL",
                    params![id, r.at, note],
                )?;
            }
        }
        tx.commit()?;
        Ok(if fresh > 0 {
            Accepted::New
        } else {
            Accepted::Duplicate
        })
    }
    /// The furthest receipt held for a report: "answered" rather than "delivered".
    pub fn receipt(&self, tag: Tag) -> Result<Option<Vec<u8>>> {
        let mut q = self.0.prepare_cached(
            "SELECT signed FROM receipts WHERE tag=?1 ORDER BY outcome DESC LIMIT 1",
        )?;
        Ok(q.query_row([tag.0], |r| r.get(0)).optional()?)
    }
    /// Recent answers that have been repeated least, to be offered again. An
    /// answer has no receipt of its own, so repetition is what makes it arrive.
    pub fn answers_to_repeat(&mut self, since: Time, limit: usize) -> Result<Vec<Vec<u8>>> {
        let mut q = self.0.prepare_cached(
            "UPDATE receipts SET repeats=repeats+1 WHERE seq IN (SELECT seq FROM receipts
             WHERE outcome=?1 AND received>=?2 ORDER BY repeats, seq LIMIT ?3) RETURNING signed",
        )?;
        let rows = q.query_map(
            params![Outcome::Answered as i64, since, limit as i64],
            |r| r.get(0),
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    /// Was this report filed here or carried through here?
    pub fn knows(&self, tag: Tag) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM reports WHERE tag=?1) OR EXISTS(SELECT 1 FROM receipts WHERE tag=?1)
             OR EXISTS(SELECT 1 FROM outbox WHERE tag=?1)",
            [tag.0],
            |r| r.get(0),
        )?)
    }
    /// Receipts after a position, and the next position to ask from.
    /// A position beyond the last one comes from before this database was replaced,
    /// so it starts again.
    pub fn receipts_since(&self, seq: i64, limit: usize) -> Result<(i64, Vec<Vec<u8>>)> {
        let last: i64 = self
            .0
            .query_row("SELECT COALESCE(MAX(seq),0) FROM receipts", [], |r| {
                r.get(0)
            })?;
        let seq = if seq > last { 0 } else { seq };
        let mut q = self
            .0
            .prepare_cached("SELECT seq,signed FROM receipts WHERE seq>?1 ORDER BY seq LIMIT ?2")?;
        let rows = q.query_map(params![seq, limit as i64], |r| {
            Ok((r.get::<_, i64>(0)?, r.get(1)?))
        })?;
        let rows: Vec<(i64, Vec<u8>)> = rows.collect::<rusqlite::Result<_>>()?;
        Ok((
            rows.last().map_or(seq, |r| r.0),
            rows.into_iter().map(|r| r.1).collect(),
        ))
    }

    /// Record a human answer. The first answer stands.
    pub fn answer(&mut self, id: ReportId, by: &str, note: &str, now: Time) -> Result<bool> {
        Ok(self.0.execute(
            "UPDATE reports SET answered=?2, answered_by=?3, note=?4 WHERE id=?1 AND answered IS NULL",
            params![id.to_string(), now, by, note],
        )? > 0)
    }

    // ---- outbox ----

    /// The most urgent report that is due. A danger-to-life report always goes
    /// before anything lower, however long the lower one has waited.
    ///
    /// No wait is longer than [`LONGEST_WAIT`]. A later date can only come from a
    /// clock that has been corrected since, so it counts as due.
    pub fn next_due(&mut self, now: Time) -> Result<Option<Outgoing>> {
        loop {
            let row: Option<(i64, Vec<u8>)> = self
                .0
                .prepare_cached(
                    "SELECT seq,envelope FROM outbox WHERE priority<?3 AND (due<=?1 OR due>?2)
                     ORDER BY priority,doubtful,seq LIMIT 1",
                )?
                .query_row(params![now, now + LONGEST_WAIT, DAMAGED], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            let Some((seq, bytes)) = row else {
                return Ok(None);
            };
            if let Ok(envelope) = Envelope::parse(&bytes) {
                return Ok(Some(Outgoing { seq, envelope }));
            }
            // One unreadable entry must not hold up everyone behind it.
            self.0.execute(
                "UPDATE outbox SET priority=?2 WHERE seq=?1",
                params![seq, DAMAGED],
            )?;
        }
    }

    /// Schedule the next attempt. Urgent reports wait at most 30 s, others 5 min.
    pub fn defer(&mut self, o: &Outgoing, now: Time) -> Result<()> {
        let tries: Option<u32> = self
            .0
            .query_row("SELECT attempts FROM outbox WHERE seq=?1", [o.seq], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(tries) = tries else { return Ok(()) }; // a receipt arrived meanwhile
        let cap = if o.envelope.class <= Priority::P1 {
            30
        } else {
            LONGEST_WAIT
        };
        let due = now + (2u64 << tries.min(10)).min(cap);
        self.0.execute(
            "UPDATE outbox SET attempts=attempts+1, due=?2 WHERE seq=?1",
            params![o.seq, due],
        )?;
        Ok(())
    }
    /// Make everything due, for instance when a link comes back.
    pub fn retry_all(&mut self, now: Time) -> Result<usize> {
        Ok(self
            .0
            .execute("UPDATE outbox SET due=?1, attempts=0 WHERE due>?1", [now])?)
    }
    pub fn queued(&self) -> Result<usize> {
        Ok(self
            .0
            .query_row("SELECT COUNT(*) FROM outbox", [], |r| r.get::<_, i64>(0))?
            as usize)
    }

    /// Delete personal data after the retention period. Reports that 112 has not
    /// confirmed are kept.
    pub fn purge_before(&mut self, cutoff: Time) -> Result<usize> {
        let tx = self.0.transaction()?;
        let n = tx.execute(
            "DELETE FROM reports WHERE received<?1 AND delivered IS NOT NULL",
            [cutoff],
        )?;
        tx.execute("DELETE FROM receipts WHERE received<?1", [cutoff])?;
        tx.execute("DELETE FROM alerts WHERE expires<?1", [cutoff])?;
        tx.commit()?;
        Ok(n)
    }

    // ---- keys, positions and the record of who did what ----

    pub fn add_revocation(&mut self, target: KeyId, signed: &[u8]) -> Result<Accepted> {
        let n = self.0.execute(
            "INSERT INTO revocations(target,signed) VALUES(?1,?2) ON CONFLICT DO NOTHING",
            params![target, signed],
        )?;
        Ok(if n > 0 {
            Accepted::New
        } else {
            Accepted::Duplicate
        })
    }
    pub fn revocations(&self) -> Result<Vec<(KeyId, Vec<u8>)>> {
        let mut q = self.0.prepare("SELECT target,signed FROM revocations")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn meta(&self, name: &str) -> Result<i64> {
        Ok(self
            .0
            .query_row("SELECT value FROM meta WHERE name=?1", [name], |r| r.get(0))
            .optional()?
            .unwrap_or(0))
    }
    pub fn set_meta(&mut self, name: &str, value: i64) -> Result<()> {
        self.0.execute(
            "INSERT INTO meta VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=?2",
            params![name, value],
        )?;
        Ok(())
    }
    pub fn record(&mut self, who: &str, action: &str, now: Time) -> Result<()> {
        self.0.execute(
            "INSERT INTO audit(at,who,action) VALUES(?1,?2,?3)",
            params![now, who, action],
        )?;
        Ok(())
    }
    /// Latest entries first, as (time, who, action).
    pub fn audit(&self, limit: usize) -> Result<Vec<(Time, String, String)>> {
        let mut q = self
            .0
            .prepare("SELECT at,who,action FROM audit ORDER BY seq DESC LIMIT ?1")?;
        let rows = q.query_map([limit as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Counts for the console, as (need, open, total).
    pub fn totals(&self) -> Result<Vec<(Need, usize, usize)>> {
        let mut q = self.0.prepare_cached(
            "SELECT need, SUM(answered IS NULL), COUNT(*) FROM reports GROUP BY need ORDER BY need",
        )?;
        let rows = q.query_map([], |r| {
            Ok((r.get::<_, u8>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (n, open, all) = row?;
            if let Ok(need) = Need::try_from(n) {
                out.push((need, open as usize, all as usize));
            }
        }
        Ok(out)
    }
}
