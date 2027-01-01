//! Reference receiver for the 112 side: opens reports, shows them to a call
//! taker, and signs the receipts and answers that travel back.

use crate::{
    envelope::{verify_carried, Outcome, Receipt},
    error::ApiError,
    keys::{key_id, Keyring, Role},
    sos::ReportId,
    store::Store,
    Time,
};
use ed25519_dalek::SigningKey;
use x25519_dalek::StaticSecret;

pub struct Centre {
    store: Store,
    pub(crate) ring: Keyring,
    sign: SigningKey,
    open: StaticSecret,
}

impl Centre {
    /// None if the keyring does not list this centre, because units would then
    /// refuse every receipt it signs.
    pub fn new(store: Store, ring: Keyring, sign: SigningKey, open: StaticSecret) -> Option<Self> {
        let id = key_id(&sign.verifying_key());
        let listed = ring.list().any(|(k, t)| k == id && t.role == Role::Centre);
        listed.then_some(Self {
            store,
            ring,
            sign,
            open,
        })
    }

    /// Take in one report and return the signed receipt. Repeats get the same
    /// receipt, so a lost reply does no harm.
    pub fn receive(&mut self, carried: &[u8], now: Time) -> Result<Vec<u8>, ApiError> {
        let (_, e) =
            verify_carried(carried, &self.ring, now).map_err(|e| ApiError::Bad(e.to_string()))?;
        if let Some(r) = self.store.receipt(e.tag)? {
            return Ok(r);
        }
        let report = e
            .open(&self.open)
            .map_err(|e| ApiError::Bad(e.to_string()))?;
        self.store.add_report(&report, None, false, now)?;
        self.issue(report.id, Outcome::Delivered, "", now)
    }
    fn issue(
        &mut self,
        id: ReportId,
        outcome: Outcome,
        note: &str,
        now: Time,
    ) -> Result<Vec<u8>, ApiError> {
        let signed = Receipt::sign(id, outcome, note, now, &self.sign);
        let r = Receipt::verify(&signed, &self.ring)
            .map_err(|_| ApiError::Internal("the centre's own key is not in its keyring".into()))?;
        self.store.add_receipt(&r, &signed, now)?;
        Ok(signed)
    }
    /// Record a person's answer and send it back to whoever filed the report.
    pub fn answer(
        &mut self,
        id: ReportId,
        by: &str,
        note: &str,
        now: Time,
    ) -> Result<bool, ApiError> {
        self.store.report(id)?.ok_or(ApiError::NotFound)?;
        if !self.store.answer(id, by, note, now)? {
            return Ok(false);
        }
        self.issue(id, Outcome::Answered, note, now)?;
        Ok(true)
    }
    pub fn store(&self) -> &Store {
        &self.store
    }
    pub fn store_mut(&mut self) -> &mut Store {
        &mut self.store
    }
}
