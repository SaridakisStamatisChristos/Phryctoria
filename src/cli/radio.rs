//! The VHF or UHF radio: a sound card and a transmit switch, or an outside modem.

use super::{args::Args, warn, Res};
use phryktoria::{
    api::lock,
    links::Link,
    node::Node,
    now,
    radio::{
        ax25::{unwrap, wrap, Call},
        kiss,
        modem::{airtime_ms, sound, Receiver, RATE},
    },
    random::{rng, Rng},
    watch::Watch,
};
use std::{
    fs::OpenOptions,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    path::PathBuf,
    process::{Child, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

/// Longest wish for one transmission. Two frames make about four seconds.
const TURN_MS: f64 = 4_000.0;
/// Time for a transmitter to come on and for the other squelch to open.
const LEAD_MS: u32 = 400;
/// The channel must be quiet this long before the unit draws lots for it.
const QUIET: Duration = Duration::from_millis(400);

/// How the program presses the transmit button.
#[derive(Debug, Clone, PartialEq)]
enum Ptt {
    /// The radio or its cable switches by itself when there is sound.
    Vox,
    /// Hamlib's `rigctld`, which knows most radios.
    Rigctld(String),
    /// The button pin of a CM108 sound adapter.
    Cm108(PathBuf),
    /// Any program, called with "on" or "off".
    Program(PathBuf),
}
impl Ptt {
    fn parse(s: &str) -> Res<Self> {
        Ok(match s.split_once('=') {
            None if s == "vox" => Self::Vox,
            Some(("rigctld", a)) => Self::Rigctld(a.into()),
            Some(("cm108", p)) => Self::Cm108(p.into()),
            Some(("program", p)) => Self::Program(p.into()),
            _ => {
                return Err(
                    "--vhf-ptt is vox, rigctld=HOST:PORT, cm108=DEVICE or program=FILE".into(),
                )
            }
        })
    }
    fn set(&self, on: bool) -> Res<()> {
        match self {
            Self::Vox => {}
            Self::Rigctld(addr) => {
                let mut s = connect(addr)?;
                writeln!(s, "T {}", u8::from(on))?;
                let mut line = String::new();
                BufReader::new(s).read_line(&mut line)?;
                if line.trim() != "RPRT 0" {
                    return Err(format!("rigctld answered {:?}", line.trim()).into());
                }
            }
            Self::Cm108(p) => {
                // Pin 3, as the common adapters wire it.
                let pin = 1 << 2;
                let report = [0, 0, if on { pin } else { 0 }, pin, 0];
                OpenOptions::new().write(true).open(p)?.write_all(&report)?;
            }
            Self::Program(p) => {
                let s = Command::new(p)
                    .arg(if on { "on" } else { "off" })
                    .status()?;
                if !s.success() {
                    return Err(format!("{}: {s}", p.display()).into());
                }
            }
        }
        Ok(())
    }
}

fn connect(addr: &str) -> Res<TcpStream> {
    let a = addr.to_socket_addrs()?.next().ok_or("no such address")?;
    let s = TcpStream::connect_timeout(&a, Duration::from_secs(3))?;
    s.set_read_timeout(Some(Duration::from_secs(1)))?;
    s.set_write_timeout(Some(Duration::from_secs(3)))?;
    Ok(s)
}

/// What the receiving and the sending side share.
struct Shared {
    node: Arc<Mutex<Node>>,
    call: Call,
    got: AtomicU32,
    sent: AtomicU32,
    /// Last moment somebody else was heard.
    used: Mutex<Instant>,
    sending: AtomicBool,
    /// The modem or sound card answers.
    works: AtomicBool,
    stop: AtomicBool,
}
impl Shared {
    fn take_in(&self, frame: &[u8]) {
        if let Some(p) = unwrap(frame) {
            self.got.fetch_add(1, Relaxed);
            warn("VHF", lock(&self.node).on_frame(p, now()));
        }
    }
    /// Frames for one turn, ready for a modem.
    fn turn(&self) -> Vec<Vec<u8>> {
        let f = lock(&self.node).next_vhf(TURN_MS, now());
        f.iter().map(|p| wrap(self.call, p)).collect()
    }
    fn tell(&self, fault: Option<String>) {
        let all = format!("↓{} ↑{}", self.got.load(Relaxed), self.sent.load(Relaxed));
        self.works.store(fault.is_none(), Relaxed);
        let text = fault.unwrap_or(all);
        lock(&self.node).links.describe(Link::VhfUhf, Some(text));
        self.show();
    }
    /// Repeated, as the operator may hand the link back to the program any time.
    fn show(&self) {
        let works = self.works.load(Relaxed);
        lock(&self.node).links.set(Link::VhfUhf, works);
    }
}

/// Keeps the transmitter from staying on, whatever happens.
pub struct Radio {
    shared: Arc<Shared>,
    ptt: Option<Ptt>,
}
impl Radio {
    pub fn silence(&self) {
        self.shared.stop.store(true, Relaxed);
        if let Some(p) = &self.ptt {
            warn("VHF transmit switch", p.set(false));
        }
    }
}
struct Pressed<'a>(&'a Ptt);
impl Drop for Pressed<'_> {
    fn drop(&mut self) {
        // A transmitter that stays on blocks the channel for everyone: insist.
        for _ in 0..5 {
            if warn("VHF transmit switch", self.0.set(false)).is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

pub fn start(args: &Args, watch: &Watch, node: &Arc<Mutex<Node>>) -> Res<Option<Radio>> {
    let Some(how) = args.get("--vhf") else {
        return Ok(None);
    };
    let call = Call::parse(args.need("--vhf-call")?)
        .ok_or("--vhf-call is up to 6 letters or digits, and -0 to -15 if you like")?;
    let duty: f64 = args.num("--vhf-duty", 25.0)?;
    if !(1.0..=100.0).contains(&duty) {
        return Err("--vhf-duty is a share of each hour, 1 to 100 percent".into());
    }
    lock(node).fit_vhf(duty / 100.0);
    let shared = Arc::new(Shared {
        node: node.clone(),
        call,
        got: AtomicU32::new(0),
        sent: AtomicU32::new(0),
        used: Mutex::new(Instant::now()),
        sending: AtomicBool::new(false),
        works: AtomicBool::new(false),
        stop: AtomicBool::new(false),
    });
    let ptt = match how.split_once('=') {
        Some(("kiss", addr)) => {
            outside_modem(watch, &shared, addr.to_owned())?;
            None
        }
        Some(("sound", device)) => {
            let ptt = Ptt::parse(args.need("--vhf-ptt")?)?;
            // It may still be pressed from before a crash.
            ptt.set(false)?;
            let squelch = !args.has("--vhf-open-squelch");
            sound_card(watch, &shared, device.to_owned(), ptt.clone(), squelch)?;
            Some(ptt)
        }
        _ => return Err("--vhf is sound=DEVICE or kiss=HOST:PORT".into()),
    };
    println!("VHF/UHF   {how}, at most {duty}% of each hour");
    Ok(Some(Radio { shared, ptt }))
}

// ---- an outside modem ----

fn outside_modem(watch: &Watch, shared: &Arc<Shared>, addr: String) -> Res<()> {
    let line: Arc<Mutex<Option<TcpStream>>> = Arc::default();
    let (s, l) = (shared.clone(), line.clone());
    let (mut reader, mut frames) = (None::<TcpStream>, kiss::Decoder::default());
    let mut buf = [0u8; 2048];
    watch.every("VHF modem", Duration::ZERO, move || {
        let Some(r) = &mut reader else {
            match connect(&addr).and_then(|c| Ok((c.try_clone()?, c))) {
                Ok((a, b)) => {
                    (reader, *lock(&l)) = (Some(a), Some(b));
                    s.tell(None);
                }
                Err(e) => {
                    s.tell(Some(format!("modem: {e}")));
                    std::thread::sleep(Duration::from_secs(5));
                }
            }
            return;
        };
        match r.read(&mut buf) {
            Ok(n) if n > 0 => {
                for f in buf[..n].iter().filter_map(|b| frames.push(*b)) {
                    s.take_in(&f);
                    s.tell(None);
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            _ => {
                (reader, *lock(&l)) = (None, None);
                s.tell(Some("the modem has closed the connection".into()));
            }
        }
    })?;
    let s = shared.clone();
    let mut free = Instant::now();
    watch.every("VHF sender", Duration::from_millis(100), move || {
        s.show();
        // The modem waits for a clear channel. Hand it one turn at a time, so that
        // an alert can still go ahead of what waits here.
        let mut line = lock(&line);
        let Some(to) = line.as_mut().filter(|_| Instant::now() >= free) else {
            return;
        };
        let turn = s.turn();
        for f in &turn {
            if warn("VHF modem", to.write_all(&kiss::encode(f))).is_none() {
                *line = None;
                return;
            }
            s.sent.fetch_add(1, Relaxed);
        }
        if !turn.is_empty() {
            let ms: f64 = turn.iter().map(|f| airtime_ms(f)).sum();
            free = Instant::now() + Duration::from_millis(ms as u64 + 500);
            drop(line);
            s.tell(None);
        }
    })?;
    Ok(())
}

// ---- a sound card ----

const FORMAT: [&str; 9] = ["-q", "-t", "raw", "-f", "S16_LE", "-c", "1", "-r", "48000"];

struct Microphone(Child, ChildStdout);
impl Drop for Microphone {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn listen(device: &str) -> Res<Microphone> {
    let mut c = Command::new("arecord")
        .args(FORMAT)
        .args(["-D", device])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let out = c.stdout.take().ok_or("no sound")?;
    Ok(Microphone(c, out))
}

fn sound_card(
    watch: &Watch,
    shared: &Arc<Shared>,
    device: String,
    ptt: Ptt,
    squelch: bool,
) -> Res<()> {
    let (s, d) = (shared.clone(), device.clone());
    let (mut mic, mut ear) = (None::<Microphone>, Receiver::default());
    let mut raw = vec![0u8; RATE as usize / 10 * 2];
    watch.every("VHF receiver", Duration::ZERO, move || {
        let Some(m) = &mut mic else {
            match listen(&d) {
                Ok(m) => {
                    mic = Some(m);
                    s.tell(None);
                }
                Err(e) => {
                    s.tell(Some(format!("arecord: {e}")));
                    std::thread::sleep(Duration::from_secs(5));
                }
            }
            return;
        };
        if m.1.read_exact(&mut raw).is_err() {
            mic = None;
            s.tell(Some("the sound card does not answer".into()));
            std::thread::sleep(Duration::from_secs(5));
            return;
        }
        if s.sending.load(Relaxed) {
            return; // its own voice
        }
        let (pairs, _) = raw.as_chunks::<2>();
        let samples: Vec<i16> = pairs.iter().map(|b| i16::from_le_bytes(*b)).collect();
        for f in ear.hear(&samples) {
            s.take_in(&f);
            s.tell(None);
        }
        if ear.busy(squelch) {
            *lock(&s.used) = Instant::now();
        }
    })?;
    let s = shared.clone();
    watch.every("VHF sender", Duration::from_millis(100), move || {
        s.show();
        // Others wait for the same silence, so each starts at a random moment.
        let quiet = lock(&s.used).elapsed() >= QUIET;
        if !quiet || s.stop.load(Relaxed) || !rng().next_u32().is_multiple_of(4) {
            return;
        }
        let turn = s.turn();
        if turn.is_empty() {
            return;
        }
        s.sending.store(true, Relaxed);
        let done = send(&device, &ptt, &sound(&turn, LEAD_MS));
        s.sending.store(false, Relaxed);
        *lock(&s.used) = Instant::now();
        match done {
            Ok(()) => {
                s.sent.fetch_add(turn.len() as u32, Relaxed);
                s.tell(None);
            }
            Err(e) => {
                eprintln!("VHF: {e}");
                s.tell(Some(e.to_string()));
            }
        }
    })?;
    Ok(())
}

fn send(device: &str, ptt: &Ptt, samples: &[i16]) -> Res<()> {
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    let length = Duration::from_secs_f64(samples.len() as f64 / f64::from(RATE));
    let _pressed = Pressed(ptt);
    ptt.set(true)?;
    let mut c = Command::new("aplay")
        .args(FORMAT)
        .args(["-D", device])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    if let Some(mut to) = c.stdin.take() {
        // In its own thread: a card that hangs must not keep the button pressed.
        std::thread::spawn(move || to.write_all(&bytes));
    }
    let begun = Instant::now();
    while begun.elapsed() < length + Duration::from_secs(3) {
        if let Some(end) = c.try_wait()? {
            return if end.success() {
                Ok(())
            } else {
                Err(format!("aplay: {end}").into())
            };
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = c.kill();
    let _ = c.wait();
    Err("the sound card does not take the sound".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transmit_switch_is_read() {
        assert_eq!(Ptt::parse("vox").unwrap(), Ptt::Vox);
        assert_eq!(
            Ptt::parse("cm108=/dev/hidraw1").unwrap(),
            Ptt::Cm108("/dev/hidraw1".into())
        );
        assert!(Ptt::parse("vox=1").is_err() && Ptt::parse("").is_err());
    }
    #[test]
    fn the_button_of_a_sound_adapter_is_pressed_and_released() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("hidraw");
        std::fs::write(&p, []).unwrap();
        let ptt = Ptt::Cm108(p.clone());
        ptt.set(true).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), [0, 0, 4, 4, 0]);
        ptt.set(false).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), [0, 0, 0, 4, 0]);
    }
    #[cfg(unix)]
    #[test]
    fn a_failed_transmission_releases_the_button() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let (p, log) = (d.path().join("ptt"), d.path().join("log"));
        std::fs::write(&p, format!("#!/bin/sh\necho $1 >> {}\n", log.display())).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(send("no-such-device", &Ptt::Program(p), &[0; 100]).is_err());
        assert_eq!(std::fs::read_to_string(log).unwrap(), "on\noff\n");
    }
}
