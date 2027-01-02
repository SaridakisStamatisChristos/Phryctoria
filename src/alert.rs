//! Official alerts: compact encoding, signatures and the authorisation policy.
//!
//! Phones cannot authenticate a cell broadcast, so every check happens here,
//! before anything reaches a transmitter.

use crate::{
    keys::{self, key_id, KeyId, Keyring, Role, SignatureError},
    wire::{Position, Reader, WireError},
    Time,
};
use ed25519_dalek::{Signature, SigningKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const MAGIC: [u8; 2] = [0xF7, 1];
const DOMAIN: &[u8] = b"phryktoria/alert/v1\0";
/// Longest free text, in bytes. Longer guidance belongs in an instruction code.
pub const MAX_TEXT: usize = 240;
/// Longest time an alert may stay valid.
pub const MAX_LIFETIME: Time = 72 * 3600;
/// Tolerated clock difference between issuer and unit.
pub const CLOCK_SKEW: Time = 300;

macro_rules! byte_enum {
    ($(#[$m:meta])* $name:ident { $($(#[$v:meta])* $var:ident = $n:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[repr(u8)]
        pub enum $name { $($(#[$v])* $var = $n),+ }
        impl TryFrom<u8> for $name {
            type Error = $crate::wire::WireError;
            fn try_from(n: u8) -> Result<Self, Self::Error> {
                match n { $($n => Ok(Self::$var),)+
                    _ => Err($crate::wire::WireError::Invalid(stringify!($name))) }
            }
        }
    };
}
pub(crate) use byte_enum;

byte_enum!(Kind { New = 1, Update = 2, Cancel = 3, Test = 4 });
byte_enum!(Hazard { Wildfire = 1, Earthquake = 2, Flood = 3, Storm = 4, Industrial = 5, Other = 6,
    /// Units before version 0.13 refuse an alert of this kind.
    Radiation = 7 });
byte_enum!(Severity { Advice = 1, Severe = 2, Extreme = 3 });

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Alert {
    #[serde(serialize_with = "as_text")]
    pub id: u64,
    pub kind: Kind,
    /// Alert this one updates or cancels; zero for a new alert.
    #[serde(serialize_with = "as_text")]
    pub refs: u64,
    pub hazard: Hazard,
    pub severity: Severity,
    pub centre: Position,
    pub radius_m: u32,
    pub starts: Time,
    pub expires: Time,
    /// Approved text stored on every unit, see [`crate::codes`].
    pub code: u16,
    pub text: String,
}

/// JavaScript loses digits above 2^53, so identifiers travel as text in JSON.
pub(crate) fn as_text<S: serde::Serializer>(id: &u64, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(id)
}

impl Alert {
    /// Canonical bytes covered by the signatures.
    pub fn encode(&self) -> Result<Vec<u8>, AlertError> {
        if self.text.len() > MAX_TEXT {
            return Err(WireError::Invalid("text length").into());
        }
        let small = |v: Time| u32::try_from(v).map_err(|_| WireError::Invalid("time"));
        let mut b = Vec::with_capacity(48 + self.text.len());
        b.extend(MAGIC);
        b.extend(self.id.to_be_bytes());
        b.push(self.kind as u8);
        b.extend(self.refs.to_be_bytes());
        b.extend([self.hazard as u8, self.severity as u8]);
        self.centre.write(&mut b);
        b.extend(self.radius_m.to_be_bytes());
        b.extend(small(self.starts)?.to_be_bytes());
        b.extend(small(self.expires)?.to_be_bytes());
        b.extend(self.code.to_be_bytes());
        b.push(self.text.len() as u8);
        b.extend(self.text.as_bytes());
        Ok(b)
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        if r.array::<2>()? != MAGIC {
            return Err(WireError::Invalid("header"));
        }
        Ok(Self {
            id: r.u64()?,
            kind: r.u8()?.try_into()?,
            refs: r.u64()?,
            hazard: r.u8()?.try_into()?,
            severity: r.u8()?.try_into()?,
            centre: Position::read(r)?,
            radius_m: r.u32()?,
            starts: r.u32()?.into(),
            expires: r.u32()?.into(),
            code: r.u16()?,
            text: r.text(MAX_TEXT)?,
        })
    }
}

/// How strongly an alert is authorised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Authority {
    /// Two different officers in the field.
    Field,
    /// The national 112 platform.
    National,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AlertError {
    #[error("malformed alert: {0}")]
    Wire(#[from] WireError),
    #[error("alert has no signature")]
    Unsigned,
    #[error(transparent)]
    Signature(#[from] SignatureError),
    #[error("a field alert needs two different officers")]
    NeedsSecondOfficer,
    #[error("alert has expired")]
    Expired,
    #[error("alert is dated in the future")]
    FromFuture,
    #[error("alert validity period is not acceptable")]
    BadLifetime,
    #[error("alert does not name a valid earlier alert")]
    BadReference,
    #[error("area radius is not acceptable")]
    BadArea,
}

/// An alert that passed every check. Only this type can reach a transmitter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    alert: Alert,
    authority: Authority,
    signed: Vec<u8>,
}

impl Verified {
    pub fn alert(&self) -> &Alert {
        &self.alert
    }
    pub fn authority(&self) -> Authority {
        self.authority
    }
    /// The original signed bytes, forwarded unchanged so the next unit can verify.
    pub fn signed(&self) -> &[u8] {
        &self.signed
    }
}

fn to_sign(body: &[u8]) -> Vec<u8> {
    [DOMAIN, body].concat()
}

/// Sign an alert with one or more keys.
pub fn sign(alert: &Alert, signers: &[&SigningKey]) -> Result<Vec<u8>, AlertError> {
    let mut out = alert.encode()?;
    let body = out.clone();
    out.push(u8::try_from(signers.len()).map_err(|_| WireError::Invalid("signature count"))?);
    for k in signers {
        out.extend(key_id(&k.verifying_key()));
        out.extend(keys::sign(k, DOMAIN, &body));
    }
    Ok(out)
}

/// Decode and check a signed alert against the keyring and the clock.
pub fn verify(bytes: &[u8], ring: &Keyring, now: Time) -> Result<Verified, AlertError> {
    let mut r = Reader::new(bytes);
    let alert = Alert::read(&mut r)?;
    let body = &bytes[..bytes.len() - r.rest()];
    let count = r.u8()?;
    if count == 0 {
        return Err(AlertError::Unsigned);
    }
    if count > 4 {
        return Err(WireError::Invalid("signature count").into());
    }
    let msg = to_sign(body);
    let mut national = false;
    let mut officers = BTreeSet::new();
    for _ in 0..count {
        let id: KeyId = r.array()?;
        let sig = Signature::from_bytes(&r.array()?);
        let t = ring.verify(id, &msg, &sig)?;
        match t.role {
            Role::National => national = true,
            Role::Field => {
                officers.insert(t.holder.as_str());
            }
            Role::Unit | Role::Centre => return Err(SignatureError::WrongRole.into()),
        }
    }
    r.finish()?;
    let authority = match (national, officers.len()) {
        (true, _) => Authority::National,
        (false, 2..) => Authority::Field,
        _ => return Err(AlertError::NeedsSecondOfficer),
    };
    if alert.expires <= alert.starts || alert.expires - alert.starts > MAX_LIFETIME {
        return Err(AlertError::BadLifetime);
    }
    if alert.expires <= now {
        return Err(AlertError::Expired);
    }
    if alert.starts > now + CLOCK_SKEW {
        return Err(AlertError::FromFuture);
    }
    if !(100..=500_000).contains(&alert.radius_m) {
        return Err(AlertError::BadArea);
    }
    let follows = matches!(alert.kind, Kind::Update | Kind::Cancel);
    if alert.id == 0 || follows == (alert.refs == 0) || alert.refs == alert.id {
        return Err(AlertError::BadReference);
    }
    Ok(Verified {
        alert,
        authority,
        signed: bytes.to_vec(),
    })
}
