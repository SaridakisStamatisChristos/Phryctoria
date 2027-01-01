//! SIM cards for the responders' 5G cell, kept in the core network's database.

use crate::{
    cell5g::{CellError, Plan, Result, NETWORK},
    wire::hex,
};
use bson::{doc, Bson, Document};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};

/// Everything a card writer needs. The secrets exist here and in the core's
/// database, nowhere else.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Card {
    pub imsi: String,
    pub holder: String,
    pub k: String,
    pub opc: String,
    pub hide_key_id: u8,
    pub hide_key: String,
    pub network: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Sim {
    pub imsi: String,
    pub holder: String,
}

/// The core's SIM database, spoken to directly over MongoDB's wire protocol.
/// Three commands do not justify a full driver.
pub struct SimDb(TcpStream);

impl SimDb {
    const MAX_REPLY: usize = 48 << 20;

    pub fn open(addr: SocketAddr) -> Result<Self> {
        if !addr.ip().is_loopback() {
            return Err(CellError::Plan("the SIM database must be on this machine"));
        }
        let s = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
        s.set_read_timeout(Some(Duration::from_secs(10)))?;
        s.set_write_timeout(Some(Duration::from_secs(10)))?;
        let mut db = Self(s);
        db.run(doc! { "createIndexes": "subscribers", "indexes": [{ "key": { "imsi": 1 }, "name": "imsi_1", "unique": true }] })?;
        Ok(db)
    }

    fn run(&mut self, mut command: Document) -> Result<Document> {
        const OP_MSG: i32 = 2013;
        let bad = |e: &dyn std::fmt::Display| CellError::Database(e.to_string());
        command.insert("$db", "open5gs");
        let body = bson::to_vec(&command).map_err(|e| bad(&e))?;
        let len = i32::try_from(21 + body.len()).map_err(|e| bad(&e))?;
        let mut msg = Vec::with_capacity(21 + body.len());
        for n in [len, 1, 0, OP_MSG, 0] {
            msg.extend_from_slice(&n.to_le_bytes());
        }
        msg.push(0);
        msg.extend_from_slice(&body);
        self.0.write_all(&msg)?;
        let mut head = [0u8; 21];
        self.0.read_exact(&mut head)?;
        let size = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if !(21..Self::MAX_REPLY).contains(&size) || head[20] != 0 {
            return Err(bad(&"unexpected reply"));
        }
        let mut reply = vec![0; size - 21];
        self.0.read_exact(&mut reply)?;
        let reply = bson::from_slice::<Document>(&reply).map_err(|e| bad(&e))?;
        let ok = matches!(reply.get("ok"), Some(Bson::Double(v)) if *v == 1.0)
            && !reply.contains_key("writeErrors");
        if ok {
            Ok(reply)
        } else {
            Err(CellError::Database(
                reply
                    .get_str("errmsg")
                    .unwrap_or("command refused")
                    .to_owned(),
            ))
        }
    }

    pub fn list(&mut self) -> Result<Vec<Sim>> {
        // One batch holds every SIM a unit can serve.
        let r = self.run(doc! { "find": "subscribers", "sort": { "imsi": 1 }, "batchSize": 10_000, "singleBatch": true,
            "projection": { "imsi": 1, "holder": 1 } })?;
        let rows = r
            .get_document("cursor")
            .and_then(|c| c.get_array("firstBatch"));
        let rows = rows.map_err(|e| CellError::Database(e.to_string()))?;
        let one = |b: &Bson| {
            let d = b.as_document()?;
            Some(Sim {
                imsi: d.get_str("imsi").ok()?.into(),
                holder: d.get_str("holder").unwrap_or("").into(),
            })
        };
        Ok(rows.iter().filter_map(one).collect())
    }

    /// Issue a SIM under the next free number.
    pub fn issue(&mut self, plan: &Plan, holder: &str) -> Result<Card> {
        if holder.trim().is_empty() {
            return Err(CellError::Plan(
                "a SIM needs a holder, so that a lost one can be found and stopped",
            ));
        }
        let plmn = plan.plmn();
        let last = self
            .list()?
            .iter()
            .filter_map(|s| s.imsi.strip_prefix(&plmn)?.parse::<u64>().ok())
            .max();
        let imsi = format!(
            "{plmn}{:0width$}",
            last.unwrap_or(0) + 1,
            width = 15 - plmn.len()
        );
        let secret = || {
            let mut b = [0u8; 16];
            OsRng.fill_bytes(&mut b);
            hex(&b).to_uppercase()
        };
        // OPc is drawn at random instead of derived from a shared operator key,
        // so opening one card says nothing about the others.
        let (k, opc) = (secret(), secret());
        let rate = || doc! { "value": 1_i32, "unit": 3_i32 }; // Gbit/s
        let ambr = || doc! { "downlink": rate(), "uplink": rate() };
        self.run(doc! { "insert": "subscribers", "documents": [{
            "schema_version": 1_i32, "imsi": &imsi, "holder": holder.trim(),
            "msisdn": [], "imeisv": [], "mme_host": [], "mme_realm": [], "purge_flag": [],
            "security": { "k": &k, "op": Bson::Null, "opc": &opc, "amf": "8000" },
            "ambr": ambr(), "access_restriction_data": 32_i32, "network_access_mode": 0_i32,
            "subscriber_status": 0_i32, "operator_determined_barring": 0_i32, "subscribed_rau_tau_timer": 12_i32,
            "slice": [{ "sst": 1_i32, "default_indicator": true, "session": [{
                "name": NETWORK, "type": 1_i32, "ambr": ambr(), "pcc_rule": [],
                "qos": { "index": 9_i32, "arp": { "priority_level": 8_i32, "pre_emption_capability": 1_i32,
                    "pre_emption_vulnerability": 1_i32 } } }] }],
        }] })?;
        Ok(Card {
            imsi,
            holder: holder.trim().into(),
            k,
            opc,
            hide_key_id: 1,
            hide_key: plan.hide_key.clone(),
            network: NETWORK.into(),
        })
    }

    /// Stop a lost SIM. It takes effect when the cell next starts, because the
    /// core remembers phones that are already signed in.
    pub fn stop(&mut self, imsi: &str) -> Result<()> {
        let r = self.run(doc! { "delete": "subscribers", "deletes": [{ "q": { "imsi": imsi }, "limit": 1_i32 }] })?;
        if r.get_i32("n") == Ok(1) {
            Ok(())
        } else {
            Err(CellError::NoSuchSim(imsi.into()))
        }
    }
}

// ---- on and off ----
