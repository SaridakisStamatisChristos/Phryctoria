//! Keys: who is trusted for what, revocation, and private key files.

use crate::random::{rng, Rng};
use crate::{
    wire::{hex, unhex, Reader, WireError},
    Time,
};
use argon2::Argon2;
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    XChaCha20Poly1305, XNonce,
};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};
use zeroize::Zeroizing;

/// What a key may sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The national 112 platform: alerts and revocations.
    National,
    /// An incident officer: alerts, together with a second officer.
    Field,
    /// A field unit: carries reports.
    Unit,
    /// The 112 intake system: receipts and answers.
    Centre,
}

pub type KeyId = [u8; 4];

pub fn key_id(key: &VerifyingKey) -> KeyId {
    let d = Sha256::digest(key.as_bytes());
    [d[0], d[1], d[2], d[3]]
}

#[derive(Debug, Clone)]
pub struct Trusted {
    pub key: VerifyingKey,
    pub role: Role,
    pub holder: String,
}

/// Public keys this unit trusts. A revoked key can never be trusted again.
#[derive(Debug, Clone, Default)]
pub struct Keyring {
    keys: HashMap<KeyId, Trusted>,
    revoked: HashSet<KeyId>,
}

/// One line of `keyring.json`.
#[derive(Debug, Serialize, Deserialize)]
pub struct KeyEntry {
    pub holder: String,
    pub role: Role,
    pub public: String,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SignatureError {
    #[error("signed with a key this unit does not trust")]
    UnknownKey,
    #[error("that key may not sign this kind of message")]
    WrongRole,
    #[error("signature does not match")]
    Mismatch,
}

impl Keyring {
    /// `holder` names the person or system. Two keys held by one person count
    /// once towards the two-person rule.
    pub fn trust(&mut self, key: VerifyingKey, role: Role, holder: &str) -> KeyId {
        let id = key_id(&key);
        if !self.revoked.contains(&id) {
            self.keys.insert(
                id,
                Trusted {
                    key,
                    role,
                    holder: holder.to_owned(),
                },
            );
        }
        id
    }
    pub fn load(path: &Path) -> std::io::Result<Self> {
        let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_owned());
        let entries: Vec<KeyEntry> = serde_json::from_str(&std::fs::read_to_string(path)?)?;
        let mut ring = Self::default();
        for e in entries {
            let raw = unhex(&e.public)
                .and_then(|b| b.try_into().ok())
                .ok_or_else(|| bad("bad public key"))?;
            let key = VerifyingKey::from_bytes(&raw).map_err(|_| bad("bad public key"))?;
            if ring.keys.contains_key(&key_id(&key)) {
                return Err(bad("two keys share an identifier; replace one"));
            }
            ring.trust(key, e.role, &e.holder);
        }
        Ok(ring)
    }
    pub fn revoke(&mut self, id: KeyId) -> bool {
        self.revoked.insert(id);
        self.keys.remove(&id).is_some()
    }
    /// Check one signature and that its key holds the needed role.
    pub fn check(
        &self,
        id: KeyId,
        role: Role,
        msg: &[u8],
        sig: &Signature,
    ) -> Result<&Trusted, SignatureError> {
        let t = self.verify(id, msg, sig)?;
        if t.role == role {
            Ok(t)
        } else {
            Err(SignatureError::WrongRole)
        }
    }
    pub fn verify(
        &self,
        id: KeyId,
        msg: &[u8],
        sig: &Signature,
    ) -> Result<&Trusted, SignatureError> {
        let t = self.keys.get(&id).ok_or(SignatureError::UnknownKey)?;
        t.key
            .verify_strict(msg, sig)
            .map_err(|_| SignatureError::Mismatch)?;
        Ok(t)
    }
    pub fn list(&self) -> impl Iterator<Item = (KeyId, &Trusted)> {
        self.keys.iter().map(|(id, t)| (*id, t))
    }
}

/// `domain` keeps a signature made for one purpose from being used for another.
pub fn sign(key: &SigningKey, domain: &[u8], body: &[u8]) -> [u8; 64] {
    key.sign(&[domain, body].concat()).to_bytes()
}

// ---- revocation ----

const REVOKE_MAGIC: [u8; 2] = [0xF8, 1];
const REVOKE_DOMAIN: &[u8] = b"phryktoria/revoke/v1\0";

/// A national order to stop trusting a key. It never expires, so replaying one
/// does no harm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revocation {
    pub target: KeyId,
    pub issued: Time,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RevocationError {
    #[error("malformed revocation: {0}")]
    Wire(#[from] WireError),
    #[error(transparent)]
    Signature(#[from] SignatureError),
}

impl Revocation {
    pub fn sign(&self, key: &SigningKey) -> Vec<u8> {
        let issued = u32::try_from(self.issued).unwrap_or(u32::MAX);
        let mut b = [&REVOKE_MAGIC[..], &self.target, &issued.to_be_bytes()].concat();
        b.extend(key_id(&key.verifying_key()));
        let sig = sign(key, REVOKE_DOMAIN, &b);
        b.extend(sig);
        b
    }
    pub fn is(bytes: &[u8]) -> bool {
        bytes.starts_with(&REVOKE_MAGIC)
    }
    pub fn verify(bytes: &[u8], ring: &Keyring) -> Result<Self, RevocationError> {
        let mut r = Reader::new(bytes);
        if r.array::<2>()? != REVOKE_MAGIC {
            return Err(WireError::Invalid("header").into());
        }
        let out = Self {
            target: r.array()?,
            issued: r.u32()?.into(),
        };
        let signer = r.array()?;
        let body = &bytes[..bytes.len() - r.rest()];
        let sig = Signature::from_bytes(&r.array()?);
        r.finish()?;
        ring.check(
            signer,
            Role::National,
            &[REVOKE_DOMAIN, body].concat(),
            &sig,
        )?;
        Ok(out)
    }
}

// ---- private key files ----

const LOCKED: &str = "phk1:";

fn derive(pass: &str, salt: &[u8]) -> std::io::Result<Zeroizing<[u8; 32]>> {
    let mut k = Zeroizing::new([0u8; 32]);
    Argon2::default() // Argon2id, 19 MiB
        .hash_password_into(pass.as_bytes(), salt, &mut k[..])
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(k)
}

/// Text for a key file, encrypted when a passphrase is given.
pub fn lock_key(key: &[u8; 32], pass: Option<&str>) -> std::io::Result<String> {
    let Some(pass) = pass else {
        return Ok(hex(key));
    };
    let (mut salt, mut nonce) = ([0u8; 16], [0u8; 24]);
    rng().fill_bytes(&mut salt);
    rng().fill_bytes(&mut nonce);
    let k = derive(pass, &salt)?;
    let body = XChaCha20Poly1305::new((&*k).into())
        .encrypt(&XNonce::from(nonce), &key[..])
        .map_err(|_| std::io::Error::other("encryption failed"))?;
    Ok(format!(
        "{LOCKED}{}{}{}",
        hex(&salt),
        hex(&nonce),
        hex(&body)
    ))
}

/// Read a key file. `ask` is called only when the file is encrypted.
pub fn read_key(
    path: &Path,
    ask: impl FnOnce() -> std::io::Result<String>,
) -> std::io::Result<Zeroizing<[u8; 32]>> {
    let bad = |m: &str| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{}: {m}", path.display()),
        )
    };
    let text = Zeroizing::new(std::fs::read_to_string(path)?);
    let Some(locked) = text.trim().strip_prefix(LOCKED) else {
        let raw = Zeroizing::new(unhex(&text).ok_or_else(|| bad("not a key file"))?);
        return Ok(Zeroizing::new(
            raw[..].try_into().map_err(|_| bad("not a key file"))?,
        ));
    };
    let raw = unhex(locked).ok_or_else(|| bad("damaged key file"))?;
    let (salt, nonce, body) = raw
        .split_first_chunk::<16>()
        .and_then(|(salt, rest)| {
            let (nonce, body) = rest.split_first_chunk::<24>()?;
            Some((salt, nonce, body))
        })
        .ok_or_else(|| bad("damaged key file"))?;
    let pass = Zeroizing::new(ask()?);
    let k = derive(&pass, salt)?;
    let plain = XChaCha20Poly1305::new((&*k).into())
        .decrypt(&XNonce::from(*nonce), body)
        .map(Zeroizing::new)
        .map_err(|_| bad("wrong passphrase"))?;
    Ok(Zeroizing::new(
        plain[..].try_into().map_err(|_| bad("damaged key file"))?,
    ))
}
