//! Command-line arguments.

use super::Res;
use phryktoria::wire::Position;
use std::path::Path;

/// Minimal `--flag value` parser.
pub struct Args(pub Vec<String>);
impl Args {
    pub fn all(&self, flag: &str) -> Vec<&str> {
        self.0
            .windows(2)
            .filter(|w| w[0] == flag)
            .map(|w| w[1].as_str())
            .collect()
    }
    pub fn get(&self, flag: &str) -> Option<&str> {
        self.all(flag).pop()
    }
    pub fn has(&self, flag: &str) -> bool {
        self.0.iter().any(|a| a == flag)
    }
    pub fn need(&self, flag: &str) -> Res<&str> {
        self.get(flag)
            .ok_or_else(|| format!("missing {flag}").into())
    }
    pub fn first(&self, what: &str) -> Res<&Path> {
        self.0
            .first()
            .filter(|a| !a.starts_with("--"))
            .map(Path::new)
            .ok_or_else(|| format!("missing {what}").into())
    }
    pub fn place(&self) -> Res<Option<Position>> {
        let Some(v) = self.get("--at") else {
            return Ok(None);
        };
        let (lat, lon) = v.split_once(',').ok_or("--at needs LAT,LON")?;
        let p = Position::from_degrees(lat.trim().parse()?, lon.trim().parse()?);
        Ok(Some(p.ok_or("--at is not a place")?))
    }
    /// Read a value through the same names the JSON interface uses.
    pub fn word<T: serde::de::DeserializeOwned>(&self, flag: &str, default: &str) -> Res<T> {
        word(self.get(flag).unwrap_or(default)).map_err(|e| format!("{flag}: {e}").into())
    }
    pub fn num<T: std::str::FromStr>(&self, flag: &str, default: T) -> Res<T> {
        self.get(flag).map_or(Ok(default), |v| {
            v.parse()
                .map_err(|_| format!("{flag}: not a valid number").into())
        })
    }
}
pub fn word<T: serde::de::DeserializeOwned>(v: &str) -> Res<T> {
    serde_json::from_value(v.into()).map_err(|_| format!("unknown value {v}").into())
}
