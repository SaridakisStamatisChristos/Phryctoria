//! Reports on their way to 112, and receipts on their way back.
//!
//! A report is encrypted to the 112 centre as soon as it is filed. Every unit
//! that carries it sees only a tag and a priority, so a captured unit gives away
//! nothing about reports filed elsewhere. Only 112 can sign a receipt, so no unit
//! can claim a delivery that did not happen.

use crate::{
    alert::CLOCK_SKEW,
    keys::{key_id, sign, KeyId, Keyring, Role, SignatureError},
    sos::{Report, ReportId},
    wire::{clip, Reader, WireError},
    Priority, Time,
};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use ed25519_dalek::{Signature, SigningKey};
use hkdf::Hkdf;
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};
use x25519_dalek::{EphemeralSecret, PublicKey, StaticSecret};

const CARRY_DOMAIN: &[u8] = b"phryktoria/carry/v1\0";
const RECEIPT_DOMAIN: &[u8] = b"phryktoria/receipt/v1\0";
const HELLO_DOMAIN: &[u8] = b"phryktoria/hello/v1\0";
/// How long a signed carrying message stays valid.
const CARRY_LIFE: Time = 600;

/// Public name of a report. The report id itself is secret: it opens the status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tag(pub [u8; 16]);

impl Tag {
    pub fn of(id: ReportId) -> Self {
        let d = Sha256::new()
            .chain_update(b"phryktoria/tag/v1\0")
            .chain_update(id.0)
            .finalize();
        let mut t = [0; 16];
        t.copy_from_slice(&d[..16]);
        Self(t)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EnvelopeError {
    #[error("malformed message: {0}")]
    Wire(#[from] WireError),
    #[error(transparent)]
    Signature(#[from] SignatureError),
    #[error("message is too old or dated in the future")]
    Stale,
    #[error("not encrypted for this centre")]
    CannotOpen,
}

fn cipher(shared: &[u8], salt: &[u8], info: &[u8]) -> XChaCha20Poly1305 {
    let mut k = [0u8; 32];
    #[allow(clippy::expect_used)] // true for every input
    Hkdf::<Sha256>::new(Some(salt), shared)
        .expand(info, &mut k)
        .expect("32 bytes is a valid length");
    XChaCha20Poly1305::new(&k.into())
}

/// A sealed report: tag, class, one-time public key, ciphertext.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub tag: Tag,
    pub class: Priority,
    bytes: Vec<u8>,
}

impl Envelope {
    pub fn seal(r: &Report, centre: &PublicKey) -> Self {
        let (tag, class) = (Tag::of(r.id), r.priority());
        let once = EphemeralSecret::random_from_rng(OsRng);
        let public = PublicKey::from(&once);
        let mut bytes = [&tag.0[..], &[class as u8], public.as_bytes()].concat();
        let salt = [public.as_bytes(), &centre.as_bytes()[..]].concat();
        // The key is used once, so a fixed nonce is safe.
        #[allow(clippy::expect_used)] // the message is far below the limit
        let body = cipher(
            once.diffie_hellman(centre).as_bytes(),
            &salt,
            b"phryktoria/report/v1",
        )
        .encrypt(
            &XNonce::default(),
            Payload {
                msg: &r.encode(),
                aad: &bytes[..17],
            },
        )
        .expect("encrypting a short message cannot fail");
        bytes.extend(body);
        Self { tag, class, bytes }
    }
    pub fn parse(bytes: &[u8]) -> Result<Self, WireError> {
        let mut r = Reader::new(bytes);
        let tag = Tag(r.array()?);
        let class = Priority::from_u8(r.u8()?)
            .filter(|c| *c != Priority::P0)
            .ok_or(WireError::Invalid("class"))?;
        r.take(32 + 16)?;
        Ok(Self {
            tag,
            class,
            bytes: bytes.to_vec(),
        })
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn open(&self, secret: &StaticSecret) -> Result<Report, EnvelopeError> {
        let once: [u8; 32] = self.bytes[17..49]
            .try_into()
            .map_err(|_| WireError::Truncated)?;
        let shared = secret.diffie_hellman(&PublicKey::from(once));
        let salt = [&once[..], PublicKey::from(secret).as_bytes()].concat();
        let plain = cipher(shared.as_bytes(), &salt, b"phryktoria/report/v1")
            .decrypt(
                &XNonce::default(),
                Payload {
                    msg: &self.bytes[49..],
                    aad: &self.bytes[..17],
                },
            )
            .map_err(|_| EnvelopeError::CannotOpen)?;
        let r = Report::decode(&plain)?;
        if shared.was_contributory() && Tag::of(r.id) == self.tag {
            Ok(r)
        } else {
            Err(EnvelopeError::CannotOpen)
        }
    }
}

/// An envelope signed by the unit that is sending it. Each attempt is signed
/// afresh, so retries travel the mesh again while copies of old ones do not.
pub fn carry(e: &Envelope, unit: &SigningKey, now: Time) -> Vec<u8> {
    let mut nonce = [0u8; 4];
    OsRng.fill_bytes(&mut nonce);
    let sent = u32::try_from(now).unwrap_or(u32::MAX).to_be_bytes();
    let mut b = [&key_id(&unit.verifying_key())[..], &sent, &nonce, e.bytes()].concat();
    b.extend(sign(unit, CARRY_DOMAIN, &b));
    b
}
pub fn verify_carried(
    bytes: &[u8],
    ring: &Keyring,
    now: Time,
) -> Result<(KeyId, Envelope), EnvelopeError> {
    let (body, sig) = bytes.split_last_chunk::<64>().ok_or(WireError::Truncated)?;
    let mut r = Reader::new(body);
    let (unit, sent, _) = (r.array()?, Time::from(r.u32()?), r.u32()?);
    ring.check(
        unit,
        Role::Unit,
        &[CARRY_DOMAIN, body].concat(),
        &Signature::from_bytes(sig),
    )?;
    if sent > now + CLOCK_SKEW || sent + CARRY_LIFE < now {
        return Err(EnvelopeError::Stale);
    }
    Ok((unit, Envelope::parse(r.take(r.rest())?)?))
}

/// Proves to the centre which unit is asking for receipts.
pub fn hello(unit: &SigningKey, now: Time) -> Vec<u8> {
    let sent = u32::try_from(now).unwrap_or(u32::MAX).to_be_bytes();
    let mut b = [&key_id(&unit.verifying_key())[..], &sent].concat();
    b.extend(sign(unit, HELLO_DOMAIN, &b));
    b
}
pub fn verify_hello(bytes: &[u8], ring: &Keyring, now: Time) -> Result<KeyId, EnvelopeError> {
    let (body, sig) = bytes.split_last_chunk::<64>().ok_or(WireError::Truncated)?;
    let mut r = Reader::new(body);
    let (unit, sent) = (r.array()?, Time::from(r.u32()?));
    r.finish()?;
    ring.check(
        unit,
        Role::Unit,
        &[HELLO_DOMAIN, body].concat(),
        &Signature::from_bytes(sig),
    )?;
    if sent > now + CLOCK_SKEW || sent + CARRY_LIFE < now {
        Err(EnvelopeError::Stale)
    } else {
        Ok(unit)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Outcome {
    Delivered = 1,
    Answered = 2,
}

/// Signed by 112. The note is encrypted with a key that only the centre and the
/// unit where the report was filed can work out, because both know the report id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub tag: Tag,
    pub outcome: Outcome,
    pub at: Time,
    note: Vec<u8>,
}

fn note_cipher(id: ReportId) -> XChaCha20Poly1305 {
    cipher(&id.0, b"phryktoria", b"phryktoria/note/v1")
}

impl Receipt {
    const MAX_NOTE: usize = 320;

    pub fn sign(
        id: ReportId,
        outcome: Outcome,
        note: &str,
        at: Time,
        centre: &SigningKey,
    ) -> Vec<u8> {
        let tag = Tag::of(id);
        let sent = u32::try_from(at).unwrap_or(u32::MAX).to_be_bytes();
        let mut b = [
            &key_id(&centre.verifying_key())[..],
            &tag.0,
            &[outcome as u8],
            &sent,
        ]
        .concat();
        if !note.is_empty() {
            let mut nonce = [0u8; 24];
            OsRng.fill_bytes(&mut nonce);
            b.extend(nonce);
            let msg = clip(note, Self::MAX_NOTE).as_bytes();
            #[allow(clippy::expect_used)] // the message is far below the limit
            let sealed = note_cipher(id)
                .encrypt(XNonce::from_slice(&nonce), Payload { msg, aad: &tag.0 })
                .expect("encrypting a short message cannot fail");
            b.extend(sealed);
        }
        b.extend(sign(centre, RECEIPT_DOMAIN, &b));
        b
    }
    pub fn verify(bytes: &[u8], ring: &Keyring) -> Result<Self, EnvelopeError> {
        let (body, sig) = bytes.split_last_chunk::<64>().ok_or(WireError::Truncated)?;
        let mut r = Reader::new(body);
        let signer = r.array()?;
        let tag = Tag(r.array()?);
        let outcome = match r.u8()? {
            1 => Outcome::Delivered,
            2 => Outcome::Answered,
            _ => return Err(WireError::Invalid("outcome").into()),
        };
        let at = r.u32()?.into();
        let note = r.take(r.rest())?.to_vec();
        ring.check(
            signer,
            Role::Centre,
            &[RECEIPT_DOMAIN, body].concat(),
            &Signature::from_bytes(sig),
        )?;
        Ok(Self {
            tag,
            outcome,
            at,
            note,
        })
    }
    pub fn note(&self, id: ReportId) -> Option<String> {
        let (nonce, body) = self.note.split_at_checked(24)?;
        let plain = note_cipher(id)
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: body,
                    aad: &self.tag.0,
                },
            )
            .ok()?;
        String::from_utf8(plain).ok()
    }
}
