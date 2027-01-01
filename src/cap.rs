//! Import of Common Alerting Protocol 1.2, the format national warning systems use.
//!
//! The XML is read, checked and reduced to a compact [`Alert`], which is then
//! signed. Areas become the smallest simple circle around their points, which
//! can only make the warned area larger, never smaller.

use crate::{
    alert::{Alert, Hazard, Kind, Severity, MAX_TEXT},
    wire::{clip, Position},
    Time,
};
use quick_xml::{escape::resolve_predefined_entity, events::Event, Reader};
use sha2::{Digest, Sha256};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

#[derive(Debug, thiserror::Error)]
pub enum CapError {
    #[error("not valid XML: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("CAP message has no usable {0}")]
    Missing(&'static str),
    #[error("the instruction is too long for a broadcast and cutting it could change its meaning; give a short text")]
    TooLong,
    #[error("CAP status {0} is not for broadcast")]
    NotPublic(String),
}

/// The same CAP identifier always gives the same alert id.
pub fn id_of(identifier: &str) -> u64 {
    let d = Sha256::digest(identifier.trim().as_bytes());
    d.first_chunk::<8>()
        .map_or(1, |b| u64::from_be_bytes(*b))
        .max(1)
}

#[derive(Default)]
struct Raw {
    fields: Vec<(String, String)>,
}
impl Raw {
    fn get(&self, k: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(n, v)| n == k && !v.is_empty())
            .map(|(_, v)| v.as_str())
    }
    fn all<'a>(&'a self, k: &'a str) -> impl Iterator<Item = &'a str> {
        self.fields
            .iter()
            .filter(move |(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    }
    fn time(&self, k: &str) -> Option<Time> {
        OffsetDateTime::parse(self.get(k)?, &Rfc3339)
            .ok()?
            .unix_timestamp()
            .try_into()
            .ok()
    }
}

/// Collect the leaf elements of the header and of one `<info>` block: the first
/// in Greek if there is one, otherwise the first.
fn read(xml: &str) -> Result<Raw, CapError> {
    let mut rd = Reader::from_str(xml);
    let (mut head, mut infos, mut info) = (Raw::default(), Vec::<Raw>::new(), false);
    let (mut name, mut text) = (String::new(), String::new());
    loop {
        match rd.read_event()? {
            Event::Start(e) => {
                name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                text.clear();
                if name == "info" {
                    info = true;
                    infos.push(Raw::default());
                }
            }
            Event::Text(t) => text.push_str(&t.decode().map_err(quick_xml::Error::from)?),
            // Only characters and the five entities XML itself defines.
            Event::GeneralRef(r) => match r.resolve_char_ref()? {
                Some(c) => text.push(c),
                None => {
                    let name = r.decode().map_err(quick_xml::Error::from)?;
                    text.push_str(
                        resolve_predefined_entity(&name)
                            .ok_or(CapError::Missing("text: unknown entity"))?,
                    );
                }
            },
            Event::CData(t) => text.push_str(&String::from_utf8_lossy(&t)),
            Event::End(e) => {
                let end = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if end == name {
                    let value = (std::mem::take(&mut name), text.trim().to_owned());
                    match infos.last_mut().filter(|_| info) {
                        Some(i) => i.fields.push(value),
                        None => head.fields.push(value),
                    }
                }
                info &= end != "info";
            }
            // A document type can define entities that expand without limit.
            Event::DocType(_) => {
                return Err(CapError::Missing(
                    "content: document types are not accepted",
                ))
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let greek = infos.iter().position(|i| {
        i.get("language")
            .is_some_and(|l| l.to_ascii_lowercase().starts_with("el"))
    });
    if !infos.is_empty() {
        head.fields
            .extend(infos.swap_remove(greek.unwrap_or(0)).fields);
    }
    Ok(head)
}

fn point(s: &str) -> Option<Position> {
    let (lat, lon) = s.trim().split_once(',')?;
    Position::from_degrees(lat.trim().parse().ok()?, lon.trim().parse().ok()?)
}

fn area(raw: &Raw) -> Option<(Position, u32)> {
    let mut discs: Vec<(Position, f64)> = Vec::new();
    for c in raw.all("circle") {
        let (p, km) = c.trim().rsplit_once(' ')?;
        discs.push((
            point(p)?,
            km.parse::<f64>()
                .ok()
                .filter(|k| k.is_finite() && *k >= 0.0)?
                * 1000.0,
        ));
    }
    for poly in raw.all("polygon") {
        for p in poly.split_whitespace() {
            discs.push((point(p)?, 0.0));
        }
    }
    let ends = |f: fn(&Position) -> i32| {
        let v = discs.iter().map(|(p, _)| f(p));
        Some((v.clone().min()?, v.max()?))
    };
    let mid = |(a, b): (i32, i32)| ((i64::from(a) + i64::from(b)) / 2) as i32;
    let centre = Position {
        lat_e6: mid(ends(|p| p.lat_e6)?),
        lon_e6: mid(ends(|p| p.lon_e6)?),
    };
    let radius = discs
        .iter()
        .map(|(p, r)| centre.distance_m(*p) + r)
        .fold(0.0, f64::max);
    Some((centre, (radius.ceil() as u32).max(100)))
}

/// Whole sentences only: half an instruction can say the opposite.
fn shorten(text: &str) -> Result<String, CapError> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.len() <= MAX_TEXT {
        return Ok(text);
    }
    let fits = clip(&text, MAX_TEXT);
    let end = [". ", "! "]
        .iter()
        .filter_map(|e| fits.rfind(e))
        .max()
        .ok_or(CapError::TooLong)?;
    Ok(fits[..=end].to_owned())
}

/// `short` replaces the message's own text when a person has shortened it.
pub fn import(xml: &str, short: Option<&str>, now: Time) -> Result<Alert, CapError> {
    let raw = read(xml)?;
    let status = raw.get("status").ok_or(CapError::Missing("status"))?;
    let kind = match (status, raw.get("msgType")) {
        ("Actual", Some("Alert")) => Kind::New,
        ("Actual", Some("Update")) => Kind::Update,
        ("Actual", Some("Cancel")) => Kind::Cancel,
        ("Actual", _) => return Err(CapError::Missing("msgType")),
        ("Test" | "Exercise", _) => Kind::Test,
        _ => return Err(CapError::NotPublic(status.to_owned())),
    };
    if raw.get("scope").is_some_and(|s| s != "Public") {
        return Err(CapError::NotPublic("scope other than Public".into()));
    }
    // References look like "sender,identifier,sent"; the last one is the newest.
    let refs = match kind {
        Kind::Update | Kind::Cancel => raw
            .get("references")
            .and_then(|r| r.split_whitespace().last())
            .and_then(|r| r.split(',').nth(1))
            .map(id_of)
            .ok_or(CapError::Missing("references"))?,
        _ => 0,
    };
    let event = raw.get("event").unwrap_or("").to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| event.contains(w));
    let hazard = match () {
        () if has(&["fire", "πυρκαγ", "φωτι"]) => Hazard::Wildfire,
        () if has(&["quake", "σεισμ"]) => Hazard::Earthquake,
        () if has(&["flood", "πλημμ"]) => Hazard::Flood,
        () if has(&["storm", "καταιγ", "κακοκαιρ"]) => Hazard::Storm,
        () if has(&["industrial", "chemical", "βιομηχ", "χημικ"]) => Hazard::Industrial,
        () => Hazard::Other,
    };
    let code = match (kind, hazard) {
        (Kind::Cancel, _) => 199,
        (_, Hazard::Wildfire) if raw.get("responseType") == Some("Evacuate") => 101,
        (_, Hazard::Flood) => 103,
        (_, Hazard::Earthquake) => 104,
        _ if raw.get("responseType") == Some("Shelter") => 102,
        _ => 0,
    };
    let severity = match raw.get("severity") {
        Some("Extreme") => Severity::Extreme,
        Some("Severe") => Severity::Severe,
        _ => Severity::Advice,
    };
    let starts = raw
        .time("onset")
        .or_else(|| raw.time("effective"))
        .unwrap_or(now)
        .max(now);
    let own = raw
        .get("instruction")
        .or_else(|| raw.get("headline"))
        .or_else(|| raw.get("description"));
    let text = shorten(short.or(own).unwrap_or(""))?;
    let (centre, radius_m) = area(&raw).ok_or(CapError::Missing("area"))?;
    Ok(Alert {
        id: id_of(
            raw.get("identifier")
                .ok_or(CapError::Missing("identifier"))?,
        ),
        kind,
        refs,
        hazard,
        severity,
        centre,
        radius_m,
        starts,
        expires: raw.time("expires").ok_or(CapError::Missing("expires"))?,
        code,
        text,
    })
}
