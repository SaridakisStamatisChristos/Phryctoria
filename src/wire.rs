//! Bounds-checked big-endian reader and writer for the compact formats.

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum WireError {
    #[error("message ends early")]
    Truncated,
    #[error("unexpected bytes after the message")]
    Trailing,
    #[error("invalid value for {0}")]
    Invalid(&'static str),
}

pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], WireError> {
        let (head, tail) = self.0.split_at_checked(n).ok_or(WireError::Truncated)?;
        self.0 = tail;
        Ok(head)
    }
    pub fn array<const N: usize>(&mut self) -> Result<[u8; N], WireError> {
        self.take(N)?.try_into().map_err(|_| WireError::Truncated)
    }
    pub fn u8(&mut self) -> Result<u8, WireError> {
        Ok(self.array::<1>()?[0])
    }
    pub fn u16(&mut self) -> Result<u16, WireError> {
        Ok(u16::from_be_bytes(self.array()?))
    }
    pub fn u32(&mut self) -> Result<u32, WireError> {
        Ok(u32::from_be_bytes(self.array()?))
    }
    pub fn i32(&mut self) -> Result<i32, WireError> {
        Ok(i32::from_be_bytes(self.array()?))
    }
    pub fn u64(&mut self) -> Result<u64, WireError> {
        Ok(u64::from_be_bytes(self.array()?))
    }
    /// A length-prefixed UTF-8 string of at most `max` bytes.
    pub fn text(&mut self, max: usize) -> Result<String, WireError> {
        let len = usize::from(self.u8()?);
        if len > max {
            return Err(WireError::Invalid("text length"));
        }
        std::str::from_utf8(self.take(len)?)
            .map(str::to_owned)
            .map_err(|_| WireError::Invalid("text encoding"))
    }
    pub fn rest(&self) -> usize {
        self.0.len()
    }
    pub fn finish(self) -> Result<(), WireError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(WireError::Trailing)
        }
    }
}

/// Cut `s` to at most `max` bytes without splitting a character.
pub fn clip(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let (pairs, odd) = s.trim().as_bytes().as_chunks::<2>();
    let nibble = |c: u8| (c as char).to_digit(16);
    odd.is_empty().then(|| {
        pairs
            .iter()
            .map(|[a, b]| Some((nibble(*a)? * 16 + nibble(*b)?) as u8))
            .collect()
    })?
}

/// A position in micro-degrees. Integers keep signatures and round trips exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Position {
    pub lat_e6: i32,
    pub lon_e6: i32,
}

impl Position {
    pub fn from_degrees(lat: f64, lon: f64) -> Option<Self> {
        let ok = lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0;
        ok.then(|| Self {
            lat_e6: (lat * 1e6).round() as i32,
            lon_e6: (lon * 1e6).round() as i32,
        })
    }
    pub fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let p = Self {
            lat_e6: r.i32()?,
            lon_e6: r.i32()?,
        };
        let ok = p.lat_e6.unsigned_abs() <= 90_000_000 && p.lon_e6.unsigned_abs() <= 180_000_000;
        if ok {
            Ok(p)
        } else {
            Err(WireError::Invalid("position"))
        }
    }
    pub fn write(self, out: &mut Vec<u8>) {
        out.extend(self.lat_e6.to_be_bytes());
        out.extend(self.lon_e6.to_be_bytes());
    }
    /// Great-circle distance in metres.
    pub fn distance_m(self, other: Self) -> f64 {
        let rad = |e6: i32| f64::from(e6) * 1e-6_f64.to_radians();
        let (a, b) = (rad(self.lat_e6), rad(other.lat_e6));
        let dlat = (b - a) / 2.0;
        let dlon = (rad(other.lon_e6) - rad(self.lon_e6)) / 2.0;
        let h = dlat.sin().powi(2) + a.cos() * b.cos() * dlon.sin().powi(2);
        2.0 * 6_371_000.0 * h.sqrt().min(1.0).asin()
    }
}
