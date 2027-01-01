//! A private 5G cell for responders, beside the LTE cell that serves the public.
//!
//! The radio and the core network are separate open-source programs (a gNB and
//! Open5GS). This module writes their settings, issues SIMs, and decides when
//! the cell may transmit. It keeps working with no link to the outside.

use crate::random::rng;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::{links::Mode, wire::hex};

/// The data network responders join. SIMs carry this name.
pub const NETWORK: &str = "responders";

#[derive(Debug, thiserror::Error)]
pub enum CellError {
    #[error("{0}")]
    Plan(&'static str),
    #[error("SIM database: {0}")]
    Io(#[from] std::io::Error),
    #[error("SIM database: {0}")]
    Database(String),
    #[error("no SIM {0}")]
    NoSuchSim(String),
}
pub(crate) type Result<T> = std::result::Result<T, CellError>;

/// What makes this network this network. The State assigns the network code and
/// the frequency.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Plan {
    pub mcc: String,
    pub mnc: String,
    /// Area code, different for each unit.
    pub tac: u32,
    pub band: u16,
    /// Channel number of the downlink centre.
    pub arfcn: u32,
    pub width_mhz: u16,
    pub scs_khz: u16,
    /// Addresses for phones; the unit takes the first.
    pub subnet: (Ipv4Addr, u8),
    /// Public half of the key that hides SIM numbers on the air. Goes on SIMs.
    pub hide_key: String,
}

impl Plan {
    pub fn check(&self) -> Result<()> {
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        let rule = |ok: bool, m| if ok { Ok(()) } else { Err(CellError::Plan(m)) };
        rule(
            self.mcc.len() == 3 && digits(&self.mcc),
            "the country code has three digits",
        )?;
        rule(
            matches!(self.mnc.len(), 2 | 3) && digits(&self.mnc),
            "the network code has two or three digits",
        )?;
        rule(
            (1..0xFF_FFFE).contains(&self.tac),
            "the area code is out of range",
        )?;
        rule(
            (1..=3_279_165).contains(&self.arfcn),
            "the channel number is out of range",
        )?;
        rule(
            matches!(self.scs_khz, 15 | 30),
            "carrier spacing is 15 or 30 kHz",
        )?;
        rule(
            (5..=100).contains(&self.width_mhz),
            "the channel is 5 to 100 MHz wide",
        )?;
        rule(
            (8..=28).contains(&self.subnet.1) && self.subnet.0.is_private(),
            "phones need a private network of /28 or larger",
        )
    }
    pub fn plmn(&self) -> String {
        format!("{}{}", self.mcc, self.mnc)
    }
    /// The unit's own address on the 5G side.
    pub fn gateway(&self) -> Ipv4Addr {
        let mask = u32::MAX << (32 - u32::from(self.subnet.1));
        Ipv4Addr::from((u32::from(self.subnet.0) & mask) + 1)
    }

    /// Settings for every Open5GS program. Each one reads its own section.
    pub fn core(&self, hide_key_file: &str, db: &str) -> String {
        let (mcc, mnc, tac, gateway) = (&self.mcc, &self.mnc, self.tac, self.gateway());
        let subnet = format!("{}/{}", self.subnet.0, self.subnet.1);
        let id = format!("{{ mcc: \"{mcc}\", mnc: \"{mnc}\" }}");
        let sbi = |n: u8| {
            format!(
                "  sbi:\n    server: [{{ address: 127.0.0.{n}, port: 7777 }}]\n    client: {{ scp: [{{ uri: \"http://127.0.0.200:7777\" }}] }}\n"
            )
        };
        let session =
            format!("  session: [{{ subnet: {subnet}, gateway: {gateway}, dnn: {NETWORK} }}]\n");
        format!(
            "# Written by `phryktoria cell5g init`. Everything listens on this machine only.
db_uri: mongodb://{db}/open5gs
global:
  parameter: {{ no_mme: true, no_sgwc: true, no_sgwu: true, no_pcrf: true, no_hss: true, no_sepp: true }}
  max: {{ ue: 256 }}
amf:
{amf}  ngap: {{ server: [{{ address: 127.0.0.5 }}] }}
  metrics: {{ server: [{{ address: 127.0.0.5, port: 9090 }}] }}
  guami: [{{ plmn_id: {id}, amf_id: {{ region: 2, set: 1 }} }}]
  tai: [{{ plmn_id: {id}, tac: {tac} }}]
  plmn_support: [{{ plmn_id: {id}, s_nssai: [{{ sst: 1 }}] }}]
  # A phone of any other network is told \"this network is not for you\" (cause 11)
  # and looks elsewhere. The core's own default, cause 7, would make it give up
  # 5G until it is restarted.
  access_control:
    - plmn_id: {id}
  # No null algorithms: calls and data are never sent in the clear.
  security: {{ integrity_order: [NIA2, NIA1], ciphering_order: [NEA2, NEA1] }}
  network_name: {{ full: \"112 Responders\", short: \"112R\" }}
  amf_name: phryktoria
  time: {{ t3512: {{ value: 540 }} }}
smf:
{smf}  pfcp: {{ server: [{{ address: 127.0.0.4 }}], client: {{ upf: [{{ address: 127.0.0.7 }}] }} }}
  gtpc: {{ server: [{{ address: 127.0.0.4 }}] }}
  gtpu: {{ server: [{{ address: 127.0.0.4 }}] }}
{session}  dns: [{gateway}]
  mtu: 1400
  ctf: {{ enabled: no }}
upf:
  pfcp: {{ server: [{{ address: 127.0.0.7 }}] }}
  gtpu: {{ server: [{{ address: 127.0.0.7 }}] }}
{session}nrf:
  serving: [{{ plmn_id: {id} }}]
  sbi: {{ server: [{{ address: 127.0.0.10, port: 7777 }}] }}
scp:
  sbi:
    server: [{{ address: 127.0.0.200, port: 7777 }}]
    client: {{ nrf: [{{ uri: \"http://127.0.0.10:7777\" }}] }}
ausf:
{ausf}udm:
  hnet: [{{ id: 1, scheme: 1, key: \"{hide_key_file}\" }}]
{udm}pcf:
{pcf}bsf:
{bsf}udr:
{udr}nssf:
  sbi:
    server: [{{ address: 127.0.0.14, port: 7777 }}]
    client:
      scp: [{{ uri: \"http://127.0.0.200:7777\" }}]
      nsi: [{{ uri: \"http://127.0.0.10:7777\", s_nssai: {{ sst: 1 }} }}]
",
            amf = sbi(5),
            smf = sbi(4),
            ausf = sbi(11),
            udm = sbi(12),
            pcf = sbi(13),
            bsf = sbi(15),
            udr = sbi(20),
        )
    }

    /// Settings for the gNB (OCUDU, formerly srsRAN Project). The radio itself
    /// is described in a second file, because it depends on the hardware.
    pub fn gnb(&self) -> String {
        let (plmn, tac) = (self.plmn(), self.tac);
        format!(
            "# Written by `phryktoria cell5g init`. Start with a second -c file for the radio.
gnb_id: {tac}
ran_node_name: phryktoria-{tac}
cu_cp:
  amf:
    addr: 127.0.0.5
    port: 38412
    bind_addr: 127.0.0.60
    supported_tracking_areas:
      - tac: {tac}
        plmn_list:
          - plmn: \"{plmn}\"
            tai_slice_support_list: [{{ sst: 1 }}]
  # The program's own default prefers no encryption (nea0) on the radio link.
  security:
    confidentiality: required
    nea_pref_list: nea2,nea1
    nia_pref_list: nia2,nia1
cell_cfg:
  dl_arfcn: {}
  band: {}
  channel_bandwidth_MHz: {}
  common_scs: {}
  plmn: \"{plmn}\"
  tac: {tac}
  pci: {}
",
            self.arfcn,
            self.band,
            self.width_mhz,
            self.scs_khz,
            // Neighbouring units differ in area code, so also in cell identity.
            tac % 1008,
        )
    }
}

/// A new key pair for hiding SIM numbers: private PEM and public hex.
pub fn new_hide_key() -> (String, String) {
    let k = StaticSecret::random_from_rng(&mut rng());
    // PKCS#8 for X25519 is a fixed header and the 32 key bytes.
    let mut der = vec![
        0x30, 0x2e, 2, 1, 0, 0x30, 5, 6, 3, 0x2b, 0x65, 0x6e, 4, 0x22, 4, 0x20,
    ];
    der.extend_from_slice(k.as_bytes());
    let pem = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        STANDARD.encode(der)
    );
    (pem, hex(PublicKey::from(&k).as_bytes()))
}

// ---- SIM cards ----

/// The cell as the operator sees it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Cell5g {
    /// An operator asked for it. Never remembered across a restart, so a unit
    /// that starts by itself does not transmit.
    pub wanted: bool,
    /// The base station is up and joined to the core.
    pub on_air: bool,
    /// Phones signed in.
    pub phones: u32,
    pub fault: Option<String>,
}

impl Cell5g {
    /// The cell is a convenience for responders. When power is short, it goes
    /// before anything that serves the public.
    pub fn should_run(&self, mode: Mode) -> bool {
        self.wanted && mode != Mode::LowPower
    }
}

/// Read the core's own report: is a base station joined, and how many phones.
pub fn read_status(gnbs: &str, phones: &str) -> Option<(bool, u32)> {
    let items = |t: &str| {
        Some(
            serde_json::from_str::<serde_json::Value>(t).ok()?["items"]
                .as_array()?
                .clone(),
        )
    };
    let up = items(gnbs)?
        .iter()
        .any(|g| g["ng"]["setup_success"] == true);
    let n = items(phones)?
        .iter()
        .filter(|p| p["cm_state"] == "connected" || p["cm_state"] == "idle")
        .count();
    Some((up, u32::try_from(n).unwrap_or(u32::MAX)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Plan {
        Plan {
            mcc: "999".into(),
            mnc: "70".into(),
            tac: 7,
            band: 78,
            arfcn: 632_628,
            width_mhz: 20,
            scs_khz: 30,
            subnet: (Ipv4Addr::new(10, 45, 0, 0), 16),
            hide_key: "ab".into(),
        }
    }

    #[test]
    fn a_wrong_plan_is_refused() {
        plan().check().unwrap();
        assert_eq!(plan().gateway(), Ipv4Addr::new(10, 45, 0, 1));
        for bad in [
            Plan {
                mcc: "99".into(),
                ..plan()
            },
            Plan {
                mnc: "7x".into(),
                ..plan()
            },
            Plan { tac: 0, ..plan() },
            Plan {
                subnet: (Ipv4Addr::new(8, 8, 8, 0), 24),
                ..plan()
            },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn settings_protect_responders_and_strangers() {
        let c = plan().core("/k.pem", "127.0.0.1:27017");
        assert!(
            !c.contains("NEA0") && !c.contains("NIA0"),
            "no unencrypted service"
        );
        assert!(c.contains("access_control:\n    - plmn_id: { mcc: \"999\", mnc: \"70\" }"));
        let g = plan().gnb();
        assert!(g.contains("nea_pref_list: nea2,nea1") && !g.contains("nea0,"));
        // Nothing but the 5G side itself may be reachable from outside.
        for part in c.split("address: ").skip(1) {
            assert!(part.starts_with("127.0.0."), "{}", &part[..20]);
        }
    }

    #[test]
    fn the_cell_waits_for_an_operator_and_gives_way_when_power_is_short() {
        let mut c = Cell5g::default();
        assert!(!c.should_run(Mode::Connected));
        c.wanted = true;
        assert!(c.should_run(Mode::Isolated));
        assert!(!c.should_run(Mode::LowPower));
    }

    #[test]
    fn hide_key_is_a_valid_x25519_file() {
        let (pem, public) = new_hide_key();
        let der = STANDARD.decode(pem.lines().nth(1).unwrap()).unwrap();
        let key: [u8; 32] = der[16..].try_into().unwrap();
        assert_eq!(
            public,
            hex(PublicKey::from(&StaticSecret::from(key)).as_bytes())
        );
    }

    #[test]
    fn status_is_read_from_the_core() {
        let g = r#"{"items":[{"gnb_id":7,"ng":{"setup_success":true}}]}"#;
        let p = r#"{"items":[{"cm_state":"connected"},{"cm_state":"idle"}]}"#;
        assert_eq!(read_status(g, p), Some((true, 2)));
        assert_eq!(
            read_status(r#"{"items":[]}"#, r#"{"items":[]}"#),
            Some((false, 0))
        );
        assert_eq!(read_status("", p), None);
    }
}
