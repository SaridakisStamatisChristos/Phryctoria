//! Reads the energy meters and works the switches.

use super::{args::Args, serial::Serial, warn, Res};
use phryktoria::{
    api::lock,
    node::Node,
    now,
    power::{gx, Plan, Power, Reading, VeDirect},
    watch::Watch,
};
use std::{
    fs,
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const VEDIRECT_BAUD: u32 = 19_200;

pub fn start(args: &Args, watch: &Watch, node: &Arc<Mutex<Node>>) -> Res<()> {
    let Some(file) = args.get("--power") else {
        return Ok(());
    };
    let plan = Plan::load(&fs::read_to_string(file)?)?;
    println!(
        "Energy    {:.0} Wh, {} parts{}",
        plan.battery_wh,
        plan.loads.len(),
        if plan.generator.is_some() {
            ", a generator"
        } else {
            ""
        }
    );
    for m in &plan.meters {
        match m.split_once('=') {
            Some(("vedirect", port)) => vedirect(watch, node, port.to_owned())?,
            Some(("gx", addr)) => system(watch, node, addr.to_owned())?,
            _ => return Err("a meter is vedirect=DEVICE or gx=HOST:502".into()),
        }
    }
    let parts: Vec<Option<PathBuf>> = plan.loads.iter().map(|l| l.switch.clone()).collect();
    let engine = plan.generator.as_ref().map(|g| g.switch.clone());
    lock(node).power = Some(Power::new(plan, now()));

    // Unknown at first, so every switch is set once at the start.
    let mut set: Vec<Option<bool>> = vec![None; parts.len() + 1];
    // A switch that failed is tried again after a while.
    let mut again = vec![Instant::now(); parts.len() + 1];
    let n = node.clone();
    watch.every("energy", Duration::from_secs(1), move || {
        let wanted: Vec<bool> = {
            let mut n = lock(&n);
            let ways = n.links.direct();
            let Some(p) = &mut n.power else { return };
            p.step(&ways, now());
            let parts = p.loads.iter().map(|l| l.on);
            parts.chain([p.generator.on]).collect()
        };
        let switches = parts.iter().map(Option::as_ref).chain([engine.as_ref()]);
        for (i, (on, switch)) in wanted.into_iter().zip(switches).enumerate() {
            let Some(program) = switch.filter(|_| set[i] != Some(on) && Instant::now() >= again[i])
            else {
                continue;
            };
            // The node is free while the program runs.
            let fault = turn(program, on).err().map(|e| e.to_string());
            let mut n = lock(&n);
            let Some(p) = &mut n.power else { return };
            let generator = i == p.loads.len();
            let s = if generator {
                &mut p.generator
            } else {
                &mut p.loads[i]
            };
            if fault.is_none() {
                set[i] = Some(on);
                // A note from the manager itself stays until the next start.
                if !generator || on {
                    s.fault = None;
                }
            } else {
                s.fault = fault;
                again[i] = Instant::now() + Duration::from_secs(10);
            }
        }
    })?;
    Ok(())
}

/// Call a switch, and do not wait for ever.
fn turn(program: &Path, on: bool) -> Res<()> {
    let name = program.display();
    let mut c = Command::new(program)
        .arg(if on { "on" } else { "off" })
        .spawn()
        .map_err(|e| format!("{name}: {e}"))?;
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if let Some(s) = c.try_wait()? {
            return if s.success() {
                Ok(())
            } else {
                Err(format!("{name}: {s}").into())
            };
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = c.kill();
    let _ = c.wait();
    Err(format!("{name} did not finish").into())
}

fn feed(node: &Mutex<Node>, r: Reading) {
    if let Some(p) = &mut lock(node).power {
        p.feed(r, now());
    }
}

fn vedirect(watch: &Watch, node: &Arc<Mutex<Node>>, path: String) -> Res<()> {
    let (node, mut port, mut words) = (node.clone(), None::<Serial>, VeDirect::default());
    let mut told = false;
    watch.every("energy meter", Duration::ZERO, move || {
        let got = match &mut port {
            Some(p) => p.read(Duration::from_secs(1)),
            None => Serial::open(&path, VEDIRECT_BAUD).map(|p| {
                (port, words, told) = (Some(p), VeDirect::default(), false);
                Vec::new()
            }),
        };
        match got {
            Ok(b) => b
                .iter()
                .filter_map(|b| words.push(*b))
                .for_each(|r| feed(&node, r)),
            Err(e) => {
                if !std::mem::replace(&mut told, true) {
                    eprintln!("energy meter: {e}");
                }
                port = None;
                std::thread::sleep(Duration::from_secs(5));
            }
        }
    })?;
    Ok(())
}

fn system(watch: &Watch, node: &Arc<Mutex<Node>>, addr: String) -> Res<()> {
    let node = node.clone();
    watch.every("energy system", Duration::from_secs(5), move || {
        if let Some(r) = warn("energy system", ask_system(&addr)).flatten() {
            feed(&node, r);
        }
    })?;
    Ok(())
}
fn ask_system(addr: &str) -> Res<Option<Reading>> {
    let wait = Duration::from_secs(3);
    let a = addr.to_socket_addrs()?.next().ok_or("no such address")?;
    let mut s = TcpStream::connect_timeout(&a, wait)?;
    s.set_read_timeout(Some(wait))?;
    s.set_write_timeout(Some(wait))?;
    let mut ask = |(at, n): (u16, u16)| -> Res<Option<Vec<u16>>> {
        s.write_all(&gx::ask(at, n))?;
        let mut m = vec![0u8; 6];
        s.read_exact(&mut m)?;
        let rest = usize::from(u16::from_be_bytes([m[4], m[5]])).min(256);
        m.resize(6 + rest, 0);
        s.read_exact(&mut m[6..])?;
        Ok(gx::answer(&m, n))
    };
    let [battery, solar] = gx::QUESTIONS;
    let Some(b) = ask(battery)? else {
        return Err("no answer about the battery".into());
    };
    // A system with no panels may refuse this one.
    let solar = ask(solar)?.and_then(|v| v.first().copied());
    Ok(gx::read(&b, solar))
}
