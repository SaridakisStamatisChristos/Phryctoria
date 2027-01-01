//! The responders' private 5G cell.

use super::{args::Args, keys::write_secret, Res};
use phryktoria::{
    cell5g::{self, Plan},
    simdb::SimDb,
};
use std::{fs, net::SocketAddr};

pub fn command(args: &Args) -> Res<()> {
    let what = args.first("init, issue, list or stop")?.to_owned();
    let rest = Args(args.0[1..].to_vec());
    let addr: SocketAddr = rest.get("--db").unwrap_or("127.0.0.1:27017").parse()?;
    match what.to_str() {
        Some("init") => {
            let dir = rest.first("DIR")?;
            let (mcc, mnc) = rest
                .need("--plmn")?
                .split_once('-')
                .ok_or("--plmn needs MCC-MNC")?;
            // Replacing the key would make every issued SIM useless.
            if dir.join("plan.json").exists() {
                return Err(format!("{} already holds a network", dir.display()).into());
            }
            let (private, public) = cell5g::new_hide_key();
            let plan = Plan {
                mcc: mcc.into(),
                mnc: mnc.into(),
                tac: rest.num("--tac", 1)?,
                band: rest.need("--band")?.parse()?,
                arfcn: rest.need("--arfcn")?.parse()?,
                width_mhz: rest.num("--width", 20)?,
                scs_khz: rest.num("--scs", 30)?,
                subnet: ([10, 45, 0, 0].into(), 16),
                hide_key: public,
            };
            plan.check()?;
            fs::create_dir_all(dir)?;
            let key = std::path::absolute(dir)?.join("hide.pem");
            write_secret(&key, &private)?;
            fs::write(
                dir.join("core.yaml"),
                plan.core(&key.display().to_string(), &addr.to_string()),
            )?;
            fs::write(dir.join("gnb.yaml"), plan.gnb())?;
            fs::write(dir.join("plan.json"), serde_json::to_string_pretty(&plan)?)?;
            println!(
                "Settings are in {}. Phones reach the unit at {}.",
                dir.display(),
                plan.gateway()
            );
        }
        Some("issue") => {
            let dir = rest.first("DIR")?;
            let plan: Plan = serde_json::from_slice(&fs::read(dir.join("plan.json"))?)?;
            let card = SimDb::open(addr)?.issue(&plan, rest.need("--holder")?)?;
            let file = dir.join(format!("card-{}.json", card.imsi));
            write_secret(&file, &serde_json::to_string_pretty(&card)?)?;
            println!("{}  {}", card.imsi, card.holder);
            eprintln!(
                "Write {} to a card, then delete the file: it holds the SIM's secrets.",
                file.display()
            );
        }
        Some("list") => {
            for s in SimDb::open(addr)?.list()? {
                println!("{}  {}", s.imsi, s.holder);
            }
        }
        Some("stop") => {
            SimDb::open(addr)?.stop(rest.need("--imsi")?)?;
            println!(
                "Stopped. Switch the 5G cell off and on to end a connection that is already open."
            );
        }
        _ => return Err("use init, issue, list or stop".into()),
    }
    Ok(())
}
