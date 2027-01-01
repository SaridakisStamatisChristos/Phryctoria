//! Readings from the unit's own hardware.

use std::{
    net::{TcpStream, ToSocketAddrs},
    path::Path,
    process::Command,
    time::Duration,
};

/// Average charge of the batteries Linux reports, or none if there are none.
pub fn battery(power_supply: &Path) -> Option<u8> {
    let read = |p: &Path, f: &str| std::fs::read_to_string(p.join(f)).ok();
    let levels: Vec<u32> = std::fs::read_dir(power_supply)
        .ok()?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| read(p, "type").is_some_and(|t| t.trim() == "Battery"))
        .filter_map(|p| read(&p, "capacity")?.trim().parse().ok())
        .filter(|c| *c <= 100)
        .collect();
    let n = u32::try_from(levels.len()).ok().filter(|n| *n > 0)?;
    u8::try_from(levels.iter().sum::<u32>() / n).ok()
}

/// Can a connection be opened at this address within three seconds?
pub fn reachable(addr: &str) -> bool {
    addr.to_socket_addrs().is_ok_and(|mut a| {
        a.any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok())
    })
}

/// What the 5G modem reports through ModemManager, for example "5G, 72%".
/// None if there is no modem or ModemManager is not installed.
pub fn modem() -> Option<String> {
    let out = Command::new("mmcli")
        .args(["-m", "any", "--output-json"])
        .output()
        .ok()?;
    parse_modem(std::str::from_utf8(&out.stdout).ok()?)
}

fn parse_modem(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let m = &v["modem"];
    let state = m["generic"]["state"].as_str()?;
    if state != "connected" {
        return Some(state.to_owned());
    }
    let has = |t: &str| {
        let list = m["generic"]["access-technologies"].as_array();
        list.is_some_and(|l| l.iter().any(|x| x == t))
    };
    // A phone network can run 4G and 5G together, which counts as 5G.
    let kind = if has("5gnr") {
        "5G"
    } else if has("lte") {
        "4G"
    } else {
        "3G/2G"
    };
    let operator = m["3gpp"]["operator-name"]
        .as_str()
        .filter(|o| !o.is_empty() && *o != "--");
    let signal = m["generic"]["signal-quality"]["value"]
        .as_str()
        .map(|s| format!("{s}%"));
    let parts: Vec<String> = [Some(kind.to_owned()), operator.map(Into::into), signal]
        .into_iter()
        .flatten()
        .collect();
    Some(parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modem_report_is_reduced_to_a_line() {
        let j = r#"{"modem":{"3gpp":{"operator-name":"TEST NET"},"generic":{"access-technologies":["lte","5gnr"],
            "signal-quality":{"recent":"yes","value":"72"},"state":"connected"}}}"#;
        assert_eq!(parse_modem(j).as_deref(), Some("5G, TEST NET, 72%"));
        let off = r#"{"modem":{"generic":{"state":"searching"}}}"#;
        assert_eq!(parse_modem(off).as_deref(), Some("searching"));
        assert_eq!(parse_modem("error: couldn't find modem"), None);
    }

    #[test]
    fn batteries_are_averaged_and_other_supplies_ignored() {
        let d = tempfile::tempdir().unwrap();
        for (name, kind, level) in [
            ("BAT0", "Battery", "80"),
            ("BAT1", "Battery", "40"),
            ("AC", "Mains", "100"),
        ] {
            std::fs::create_dir(d.path().join(name)).unwrap();
            std::fs::write(d.path().join(name).join("type"), format!("{kind}\n")).unwrap();
            std::fs::write(d.path().join(name).join("capacity"), format!("{level}\n")).unwrap();
        }
        assert_eq!(battery(d.path()), Some(60));
        assert_eq!(battery(Path::new("/nowhere")), None);
    }
}
