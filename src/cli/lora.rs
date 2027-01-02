//! Runs a LoRa radio on a serial port.

use super::{args::Args, serial::Serial, Res};
use phryktoria::{
    api::lock,
    links::Link,
    mesh::Radio,
    node::Node,
    now,
    radio::{
        kiss,
        lora::{rnode, rui3, Kind, Settings},
    },
    watch::Watch,
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const BAUD: u32 = 115_200;
/// How often a quiet radio is asked whether it still works.
const CHECK: Duration = Duration::from_secs(20);

/// The radio asked for on the command line, and its share of each hour.
pub struct Choice {
    kind: Kind,
    port: String,
    set: Settings,
    pub duty: f64,
}
impl Choice {
    pub fn read(args: &Args) -> Res<Option<Self>> {
        let Some(how) = args.get("--lora") else {
            return Ok(None);
        };
        let (kind, port) = match how.split_once('=') {
            Some(("rnode", p)) => (Kind::Rnode, p),
            Some(("rui3", p)) => (Kind::Rui3, p),
            _ => return Err("--lora is rnode=DEVICE or rui3=DEVICE".into()),
        };
        let usual = Settings::default();
        let mhz: f64 = args.num("--lora-mhz", f64::from(usual.hz) / 1e6)?;
        let set = Settings {
            hz: (mhz * 1e6).round().clamp(0.0, 4e9) as u32,
            dbm: args.num("--lora-dbm", usual.dbm)?,
            spreading: args.num("--lora-spreading", usual.spreading)?,
            bandwidth_hz: 1000 * args.num("--lora-khz", usual.bandwidth_hz / 1000)?.min(1000),
        };
        set.check()?;
        // A frequency from the State comes with its own limit.
        let duty = match args.get("--lora-licensed-duty") {
            Some(_) => args.num("--lora-licensed-duty", 0.0)? / 100.0,
            None => set.open_band()?,
        };
        if !(duty > 0.0 && duty <= 1.0) {
            return Err(
                "--lora-licensed-duty is a share of each hour, above 0 to 100 percent".into(),
            );
        }
        Ok(Some(Self {
            kind,
            port: port.into(),
            set,
            duty,
        }))
    }
    pub fn modulation(&self) -> Radio {
        self.kind.modulation(&self.set)
    }

    pub fn start(self, watch: &Watch, node: &Arc<Mutex<Node>>) -> Res<()> {
        println!(
            "LoRa      {} on {:.3} MHz, at most {}% of each hour",
            self.port,
            f64::from(self.set.hz) / 1e6,
            self.duty * 100.0
        );
        let (node, mut radio) = (node.clone(), None::<Box<dyn Module>>);
        let (mut got, mut sent) = (0u32, 0u32);
        let mut free = Instant::now();
        let air = self.modulation();
        watch.every("LoRa radio", Duration::ZERO, move || {
            let Some(r) = &mut radio else {
                let opened: Res<Box<dyn Module>> = match self.kind {
                    Kind::Rnode => Rnode::open(&self.port, self.set).map(|r| Box::new(r) as _),
                    Kind::Rui3 => Rui3::open(&self.port, self.set).map(|r| Box::new(r) as _),
                };
                match opened {
                    Ok(r) => {
                        radio = Some(r);
                        tell(&node, Ok(format!("↓{got} ↑{sent}")));
                    }
                    Err(e) => {
                        tell(&node, Err(format!("LoRa: {e}")));
                        std::thread::sleep(Duration::from_secs(5));
                    }
                }
                return;
            };
            let mut turn = || -> Res<bool> {
                let heard = r.listen(Duration::from_millis(50))?;
                let mut news = !heard.is_empty();
                for f in heard {
                    got += 1;
                    super::warn("LoRa", lock(&node).on_frame(&f, now()));
                }
                if Instant::now() >= free {
                    let next = {
                        let mut n = lock(&node);
                        if !n.links.is_up(Link::Mesh) {
                            n.clear_radio(); // an operator has silenced it
                        }
                        n.next_frame(now())
                    };
                    if let Some(f) = next {
                        r.send(&f)?;
                        sent += 1;
                        // Others need the channel too, and the radio's queue is short.
                        let ms = air.airtime_ms(f.len() + 1);
                        free = Instant::now() + Duration::from_secs_f64(ms * 1.2e-3 + 0.05);
                        news = true;
                    }
                }
                Ok(news)
            };
            match turn() {
                Ok(true) => tell(&node, Ok(format!("↓{got} ↑{sent}"))),
                Ok(false) => lock(&node).links.set(Link::Mesh, true),
                Err(e) => {
                    eprintln!("LoRa: {e}");
                    tell(&node, Err(format!("LoRa: {e}")));
                    radio = None;
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        })?;
        Ok(())
    }
}

/// Show on the console whether the radio works, and what it has done.
fn tell(node: &Mutex<Node>, state: Result<String, String>) {
    let mut n = lock(node);
    n.links.set(Link::Mesh, state.is_ok());
    let text = state.unwrap_or_else(|e| e);
    n.links.describe(Link::Mesh, Some(text));
}

trait Module: Send {
    /// Frames that arrive within this time. An error means: start over.
    fn listen(&mut self, wait: Duration) -> Res<Vec<Vec<u8>>>;
    fn send(&mut self, frame: &[u8]) -> Res<()>;
}

// ---- RNode ----

struct Rnode {
    port: Serial,
    set: Settings,
    words: kiss::Decoder,
    asked: Instant,
    answered: Instant,
}
impl Rnode {
    fn open(port: &str, set: Settings) -> Res<Self> {
        let mut r = Self {
            port: Serial::open(port, BAUD)?,
            set,
            words: kiss::Decoder::default(),
            asked: Instant::now(),
            answered: Instant::now(),
        };
        // Many boards restart when the port is opened, and need a moment.
        let here = |e: &rnode::Event| *e == rnode::Event::Here;
        let found = (0..8).any(|_| r.ask(&rnode::hello(), Duration::from_secs(1), here).is_ok());
        if !found {
            return Err("no RNode answers on this port".into());
        }
        r.port.write(&rnode::off())?;
        let on = |e: &rnode::Event| *e == rnode::Event::On(true);
        r.ask(&rnode::start(&set), Duration::from_secs(4), on)?;
        Ok(r)
    }
    /// Send words, and wait for the answer that `enough` looks for.
    fn ask(
        &mut self,
        words: &[u8],
        wait: Duration,
        enough: impl Fn(&rnode::Event) -> bool,
    ) -> Res<()> {
        self.port.write(words)?;
        let end = Instant::now() + wait;
        while Instant::now() < end {
            for e in self.events(Duration::from_millis(50))? {
                if enough(&e) {
                    return Ok(());
                }
                // It is being set up, so a restart is no surprise.
                if let rnode::Event::Frame(_) | rnode::Event::Restarted = e {
                    continue;
                }
                self.judge(&e)?;
            }
        }
        Err("the radio does not start with these settings".into())
    }
    fn events(&mut self, wait: Duration) -> Res<Vec<rnode::Event>> {
        let bytes = self.port.read(wait)?;
        let words = bytes.iter().filter_map(|b| self.words.next(*b));
        Ok(words.map(|(k, b)| rnode::read(k, &b)).collect())
    }
    fn judge(&self, e: &rnode::Event) -> Res<()> {
        match e {
            rnode::Event::Fault(why) => Err((*why).into()),
            rnode::Event::Restarted => Err("the radio has restarted".into()),
            rnode::Event::Set(what, v) if !rnode::agrees(&self.set, what, *v) => {
                Err(format!("the radio has taken {v} as its {what}").into())
            }
            _ => Ok(()),
        }
    }
}
impl Module for Rnode {
    fn listen(&mut self, wait: Duration) -> Res<Vec<Vec<u8>>> {
        let mut out = Vec::new();
        for e in self.events(wait)? {
            self.judge(&e)?;
            match e {
                rnode::Event::On(true) => self.answered = Instant::now(),
                rnode::Event::On(false) => return Err("the radio went off".into()),
                rnode::Event::Frame(f) => out.push(f),
                _ => {}
            }
        }
        if self.asked.elapsed() > CHECK {
            if self.answered.elapsed() > 2 * CHECK + Duration::from_secs(5) {
                return Err("the radio does not answer".into());
            }
            self.asked = Instant::now();
            self.port.write(&rnode::ask_state())?;
        }
        Ok(out)
    }
    fn send(&mut self, frame: &[u8]) -> Res<()> {
        self.port.write(&rnode::send(frame))
    }
}

// ---- RUI3 ----

struct Rui3 {
    port: Serial,
    line: Vec<u8>,
    heard: Vec<Vec<u8>>,
    used: Instant,
}
impl Rui3 {
    fn open(port: &str, set: Settings) -> Res<Self> {
        let mut r = Self {
            port: Serial::open(port, BAUD)?,
            line: Vec::new(),
            heard: Vec::new(),
            used: Instant::now(),
        };
        // Ends whatever stands half written on the line.
        r.port.write(b"\r\n")?;
        r.port.read(Duration::from_millis(200))?;
        if !(0..3).any(|_| r.ask("AT", "AT").is_ok()) {
            return Err("no RUI3 module answers on this port".into());
        }
        // Changing the mode restarts the module, which then may not say OK.
        let _ = r.ask(rui3::TO_RADIO_MODE, "AT+NWM");
        while !r.lines(Duration::from_millis(1500))?.is_empty() {}
        // Refused if it does not listen, which is just as well.
        let _ = r.ask(rui3::STOP_LISTENING, "AT+PRECV");
        r.ask(&rui3::settings(&set), "AT+P2P")?;
        r.ask(rui3::LISTEN, "AT+PRECV")?;
        Ok(r)
    }
    fn lines(&mut self, wait: Duration) -> Res<Vec<rui3::Line>> {
        let mut out = Vec::new();
        for b in self.port.read(wait)? {
            if b != b'\n' {
                self.line.push(b);
                if self.line.len() > 1024 {
                    self.line.clear();
                }
                continue;
            }
            let text = String::from_utf8_lossy(&std::mem::take(&mut self.line)).into_owned();
            match rui3::read(&text) {
                rui3::Line::Frame(f) => self.heard.push(f),
                rui3::Line::Other if text.trim().is_empty() => {}
                l => out.push(l),
            }
        }
        Ok(out)
    }
    /// Give a command and wait for OK.
    fn ask(&mut self, command: &str, name: &str) -> Res<()> {
        self.used = Instant::now();
        self.port.write(format!("{command}\r\n").as_bytes())?;
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            for l in self.lines(Duration::from_millis(50))? {
                match l {
                    rui3::Line::Ok => return Ok(()),
                    rui3::Line::Refused(why) => return Err(format!("{name}: {why}").into()),
                    _ => {}
                }
            }
        }
        Err(format!("{name}: no answer").into())
    }
}
impl Module for Rui3 {
    fn listen(&mut self, wait: Duration) -> Res<Vec<Vec<u8>>> {
        if self.lines(wait)?.contains(&rui3::Line::Restarted) {
            return Err("the module has restarted".into());
        }
        if self.used.elapsed() > CHECK {
            // Shows that it lives, and makes sure that it listens.
            self.ask(rui3::STOP_LISTENING, "AT+PRECV")?;
            self.ask(rui3::LISTEN, "AT+PRECV")?;
        }
        Ok(std::mem::take(&mut self.heard))
    }
    fn send(&mut self, frame: &[u8]) -> Res<()> {
        // It cannot send while it listens.
        self.ask(rui3::STOP_LISTENING, "AT+PRECV")?;
        self.ask(&rui3::send(frame), "AT+PSEND")?;
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if self
                .lines(Duration::from_millis(50))?
                .contains(&rui3::Line::Sent)
            {
                break;
            }
            if Instant::now() > end {
                return Err("the module did not send".into());
            }
        }
        self.ask(rui3::LISTEN, "AT+PRECV")
    }
}
