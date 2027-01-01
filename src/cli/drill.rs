//! Drills in the terminal, or against a running unit.

use super::{
    args::{word, Args},
    warn, Res,
};
use phryktoria::{
    drill::{ground, Scenario, Truth, What, World},
    fire::FuelBed,
    now,
};
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

/// Play an invented event, in one of three ways.
pub fn drill(args: &Args) -> Res<()> {
    let what = args
        .first("wildfire, flood or files")?
        .to_string_lossy()
        .into_owned();
    if what == "files" {
        let dir = PathBuf::from(args.0.get(1).ok_or("missing DIR")?);
        fs::create_dir_all(&dir)?;
        for (name, text) in ground::files() {
            fs::write(dir.join(name), text)?;
        }
        println!(
            "Wrote region.json, height.asc, fuel.asc and sensors.json to {}",
            dir.display()
        );
        return Ok(());
    }
    let scenario: Scenario = word(&what)?;
    let seed = args.num("--seed", 1)?;
    if let Some(url) = args.get("--to") {
        return drill_live(scenario, seed, url, args.num("--from", 0)?);
    }
    let after = match args.get("--sign-after") {
        Some("never") => None,
        _ => Some(args.num("--sign-after", 4u64)?),
    };
    let mut w = World::new(scenario, seed, now())?;
    if scenario == Scenario::Wildfire {
        w.truth.ignite(Truth::START_M, Truth::START_AT);
    }
    let (mut told, mut sign_at) = (0, None);
    for minute in 1..=240u64 {
        w.run(60)?;
        // The officers decide once a forecast names a place.
        let named = w
            .outlook()
            .is_some_and(|f| f.risks.iter().any(|r| r.threatened()));
        if named && sign_at.is_none() {
            sign_at = after.map(|a| minute + a);
        }
        if sign_at == Some(minute) {
            w.sign(0)?;
            w.sign(1)?;
        }
        for e in &w.events[told..] {
            if args.has("--json") {
                println!("{}", serde_json::to_string(e)?);
            } else {
                println!(
                    "{:>2}:{:02}  {}",
                    e.at / 3600,
                    e.at / 60 % 60,
                    story(&e.what)
                );
            }
        }
        told = w.events.len();
    }
    Ok(())
}
fn story(e: &What) -> String {
    let min = |s: &u64| s / 60;
    match e {
        What::Started => "The drill begins. Every sensor is quiet.".into(),
        What::Detected { sensor } => format!("{sensor} raises an alarm."),
        What::Confirmed { sensors } => format!("{sensors} sensors agree: confirmed."),
        What::Forecast {
            place,
            chance,
            soonest,
            likely,
        } => {
            let likely = likely.map_or(String::new(), |l| {
                format!(", most likely at {}:{:02}", l / 3600, l / 60 % 60)
            });
            format!(
                "Forecast: {place} threatened ({chance}%), at the earliest at {}:{:02}{likely}.",
                soonest / 3600,
                soonest / 60 % 60
            )
        }
        What::AtCentre { text } => format!("112 has received and signed for: {text}"),
        What::Signed { officer } => format!("Officer {} signs the alert.", ["A", "B"][*officer]),
        What::OnAir { unit, places } => format!(
            "Unit {} warns every phone in {}.",
            unit + 1,
            places.join(", ")
        ),
        What::Reached {
            place,
            warned_before: Some(w),
        } => format!("The danger reaches {place}, warned {} minutes ago.", min(w)),
        What::Reached {
            place,
            warned_before: None,
        } => format!("The danger reaches {place}. Nobody was warned."),
    }
}
/// Send readings to a unit that runs elsewhere, as its LoRaWAN server would.
fn drill_live(scenario: Scenario, seed: u64, url: &str, from: u64) -> Res<()> {
    let region = Arc::new(ground::region()?);
    let bed = Arc::new(FuelBed::new(&region));
    let mut truth = Truth::new(region, bed, scenario, seed).ok_or("the region has no river")?;
    if scenario == Scenario::Wildfire {
        truth.ignite(Truth::START_M, Truth::START_AT);
    }
    while truth.at < from * 60 {
        truth.step();
    }
    let web: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    let url = format!("{}/?event=up", url.trim_end_matches('/'));
    let begun = now() - truth.at;
    let mut minute = 0;
    while truth.at < 240 * 60 {
        while now() < begun + truth.at + Truth::STEP {
            std::thread::sleep(Duration::from_millis(20));
        }
        truth.step();
        for body in truth.readings() {
            let sent = web
                .post(&url)
                .content_type("application/json")
                .send(body.to_string());
            warn("sensor reading", sent);
        }
        if truth.at / 60 != minute {
            minute = truth.at / 60;
            let w = truth.wind_now();
            println!(
                "{:>2}:{:02}  wind {:.0} m/s, rain {:.0} mm/h",
                minute / 60,
                minute % 60,
                w.speed,
                truth.rain_now()
            );
        }
    }
    Ok(())
}
