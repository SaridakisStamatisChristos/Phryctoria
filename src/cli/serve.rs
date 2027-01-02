//! The field unit and the 112 centre.

use super::{
    args::{word, Args},
    cameras,
    keys::{ask, operators, signing_key},
    lora, power, radio, warn,
    web::{run, Site},
    Res,
};
use phryktoria::{
    api::{lock, operator, public, sensor_intake, App},
    cell5g::{self, Cell5g},
    centre::Centre,
    clock_is_lost,
    desk::{desk, intake},
    forecast::Forecaster,
    health,
    keys::{key_id, read_key, Keyring, Role},
    links::Link,
    node::{Config, Identity, Node},
    now,
    power::Power,
    region::Region,
    sensors::Sensors,
    store::Store,
    training,
    uplink::{self, CentreLink, Target, UplinkError},
    watch::Watch,
    wire::unhex,
};
use std::{
    fs,
    io::ErrorKind,
    net::{SocketAddr, UdpSocket},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use x25519_dalek::StaticSecret;

/// A small computer may need minutes for a forecast that takes seconds on a large one.
const FORECAST_TIME: Duration = Duration::from_secs(1200);

type SharedNode = Arc<Mutex<Node>>;

/// Connections at a time, in total and for each address. One page of a phone uses
/// up to six. Together they stay far below the limit in `phryktoria.service`.
const PUBLIC: (usize, usize) = (400, 16);
const PRIVATE: (usize, usize) = (64, 64);
const INTAKE: (usize, usize) = (2000, 64);

/// Read `--flag LINK=VALUE` arguments.
fn pairs(args: &Args, flag: &str) -> Res<Vec<(Link, String)>> {
    let one = |p: &str| {
        let (l, v) = p
            .split_once('=')
            .ok_or_else(|| format!("{flag} needs LINK=VALUE"))?;
        Ok((word::<Link>(l)?, v.to_owned()))
    };
    args.all(flag).into_iter().map(one).collect()
}

/// A connection to 112 for each link. Without `--link`, one connection serves
/// all of them and the operating system chooses the route.
struct Uplinks {
    by_link: Vec<(Link, CentreLink)>,
    any: CentreLink,
}
impl Uplinks {
    fn over(&self, link: Link) -> &CentreLink {
        self.by_link
            .iter()
            .find(|(l, _)| *l == link)
            .map_or(&self.any, |(_, c)| c)
    }
    /// Send over the best link, and at once over the next if that one fails.
    fn deliver(&self, node: &Mutex<Node>, links: &[Link], body: &[u8]) -> Option<Vec<u8>> {
        for &link in links {
            match self.over(link).deliver(body) {
                Ok(receipt) => return Some(receipt),
                Err(e) => {
                    eprintln!("{link:?}: {e}");
                    if matches!(e, UplinkError::Refused(_)) {
                        return None;
                    }
                    lock(node).links.probe(link, false, now());
                }
            }
        }
        None
    }
}

/// Send waiting reports, most urgent first, then ask for answers.
fn upload(node: &Mutex<Node>, centre: &Uplinks, last_news: Option<&mut Option<Instant>>) {
    // After a while the thread reports back, so that a hang can be told from work.
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(60) {
        // A statement of its own, so the lock is released before the network call.
        let next = warn("outbox", lock(node).next_upload(now()));
        let Some(Some(u)) = next else { break };
        let reply = centre.deliver(node, &u.links, &u.body); // the node is free meanwhile
        if warn("receipt", lock(node).uploaded(&u, reply, now())) != Some(true) {
            break;
        }
    }
    let Some(last_news) = last_news else { return };
    if last_news.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
        return;
    }
    let (links, since, hello) = {
        let n = lock(node);
        (
            n.links.direct(),
            n.store().meta("news").unwrap_or(0),
            n.hello(now()),
        )
    };
    *last_news = Some(Instant::now());
    for link in links {
        match centre.over(link).news(since, &hello) {
            Ok((next, list)) => {
                let mut n = lock(node);
                // Ask for the same again if one could not be stored.
                let mut stored = list
                    .iter()
                    .map(|r| warn("receipt", n.accept_receipt(r, now())));
                if stored.all(|s| s.is_some()) {
                    warn("news position", n.store_mut().set_meta("news", next));
                }
                return;
            }
            Err(e) => eprintln!("{link:?}: {e}"),
        }
    }
}

/// Keep the 5G cell in the state the operator and the battery call for.
fn run_cell5g(watch: &Watch, node: Arc<Mutex<Node>>, program: PathBuf, url: String) -> Res<()> {
    let config = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(3)))
        .build();
    let web = ureq::Agent::new_with_config(config);
    // Unknown at first, so a cell left running by an earlier start goes off.
    let mut set: Option<bool> = None;
    watch.every("5G cell", Duration::from_secs(1), move || {
        let want = {
            let mut n = lock(&node);
            let mode = n.mode();
            n.cell5g.as_ref().is_some_and(|c| c.should_run(mode))
                && !n.power.as_ref().is_some_and(Power::stops_cell5g)
        };
        let mut fault = None;
        if set != Some(want) {
            let done = Command::new(&program)
                .arg(if want { "on" } else { "off" })
                .status();
            match done {
                Ok(s) if s.success() => set = Some(want),
                Ok(s) => fault = Some(format!("{}: {s}", program.display())),
                Err(e) => fault = Some(format!("{}: {e}", program.display())),
            }
        }
        let get = |what: &str| -> Option<String> {
            let mut r = web.get(format!("{url}/{what}?page=-1")).call().ok()?;
            r.body_mut()
                .with_config()
                .limit(4 << 20)
                .read_to_string()
                .ok()
        };
        let status = get("gnb-info").and_then(|g| cell5g::read_status(&g, &get("ue-info")?));
        if let Some(c) = &mut lock(&node).cell5g {
            (c.on_air, c.phones) = status.unwrap_or_default();
            c.fault = fault;
        }
    })?;
    Ok(())
}

/// A program that cannot start helps nobody, so a damaged database is replaced.
fn open_store(path: &Path) -> Res<Store> {
    let (store, damaged) = Store::open_or_set_aside(path, now())?;
    if let Some(old) = damaged {
        eprintln!("The database was damaged and is kept as {}.", old.display());
    }
    Ok(store)
}

/// Keys, settings and the database of this unit.
fn load_node(args: &Args, keys: &Path) -> Res<Node> {
    let data = PathBuf::from(args.need("--data")?);
    fs::create_dir_all(&data)?;
    let key = signing_key(args.need("--key")?)?;
    let ring = Keyring::load(&keys.join("keyring.json"))?;
    let me = key_id(&key.verifying_key());
    if !ring.list().any(|(id, t)| id == me && t.role == Role::Unit) {
        return Err("this unit's key is not listed as a unit in keyring.json".into());
    }
    let centre_pub: [u8; 32] = unhex(&fs::read_to_string(keys.join("centre.pub"))?)
        .and_then(|b| b.try_into().ok())
        .ok_or("centre.pub is damaged")?;
    let lora = lora::Choice::read(args)?;
    let usual = Config::default();
    let cfg = Config {
        name: args.get("--name").unwrap_or("Unit 1").into(),
        position: args.place()?,
        duty_cycle: lora.as_ref().map_or(usual.duty_cycle, |l| l.duty),
        radio: lora.as_ref().map_or(usual.radio, lora::Choice::modulation),
        ..usual
    };
    let id = Identity {
        key,
        centre: centre_pub.into(),
    };
    if clock_is_lost(now()) {
        eprintln!("The clock is wrong. Set it, or no alert can be checked.");
    }
    Ok(Node::new(
        cfg,
        open_store(&data.join("unit.db"))?,
        ring,
        id,
    )?)
}

/// Connections, battery, and reports too old to keep.
fn start_upkeep(args: &Args, watch: &Watch, node: &SharedNode) -> Res<()> {
    for (link, addr) in pairs(args, "--probe")? {
        let n = node.clone();
        watch.every("link probe", Duration::from_secs(5), move || {
            let ok = health::reachable(&addr);
            lock(&n).links.probe(link, ok, now());
        })?;
    }
    let power = PathBuf::from(
        args.get("--battery-path")
            .unwrap_or("/sys/class/power_supply"),
    );
    let n = node.clone();
    watch.every("battery", Duration::from_secs(10), move || {
        let level = health::battery(&power);
        let mut n = lock(&n);
        // The battery monitor knows better than the computer's own battery.
        let monitor = n.power.as_ref().and_then(|p| p.charge(now()));
        let level = monitor.map_or(level, |c| Some(c as u8));
        if let Some(b) = level.filter(|_| !n.battery_manual) {
            n.battery = b;
        }
    })?;
    let keep = 86_400 * args.num("--keep-days", 30u64)?;
    let n = node.clone();
    watch.every("retention", Duration::from_secs(3600), move || {
        warn(
            "retention",
            lock(&n)
                .store_mut()
                .purge_before(now().saturating_sub(keep)),
        );
    })?;
    Ok(())
}

/// Sensors, and the forecast of fires and floods.
fn start_sensing(args: &Args, watch: &Watch, node: &SharedNode) -> Res<()> {
    if let Some(file) = args.get("--sensor-list") {
        let sensors = Sensors::load(&fs::read_to_string(file)?)?;
        println!("Sensors   {} listed", sensors.len());
        lock(node).sensors = sensors;
    }
    if let Some(file) = args.get("--region") {
        let region = Region::load(Path::new(file))?;
        println!("Region    {}, {} places", region.name, region.places.len());
        lock(node).forecaster = Some(Forecaster::new(Arc::new(region)));
        let n = node.clone();
        watch.within(
            FORECAST_TIME,
            "forecast",
            Duration::from_secs(1),
            move || {
                // A statement of its own, so the node is free while the forecast runs.
                let job = lock(&n).next_forecast(now());
                if let Some(f) = job.and_then(|j| j.run()) {
                    warn("forecast", lock(&n).accept_forecast(f, now()));
                }
            },
        )?;
    }
    Ok(())
}

/// The responders' 5G network, off until an operator starts it.
fn start_cell5g(args: &Args, watch: &Watch, node: &SharedNode) -> Res<()> {
    if let Some(program) = args.get("--cell5g-switch") {
        lock(node).cell5g = Some(Cell5g::default());
        let url = args
            .get("--cell5g-status")
            .unwrap_or("http://127.0.0.5:9090");
        run_cell5g(
            watch,
            node.clone(),
            program.into(),
            url.trim_end_matches('/').into(),
        )?;
    }
    Ok(())
}

/// Everything that goes to 112 and back.
fn start_uplinks(args: &Args, watch: &Watch, node: &SharedNode) -> Res<()> {
    let Some(url) = args.get("--centre") else {
        eprintln!("No --centre given: reports wait here or travel the mesh.");
        return Ok(());
    };
    let cert = fs::read(args.need("--centre-cert")?)?;
    let addr = args.get("--centre-addr").map(str::parse).transpose()?;
    let target = Target {
        url,
        cert: &cert,
        addr,
    };
    let ties = pairs(args, "--link")?;
    for (_, d) in ties.iter().filter(|(_, d)| uplink::drops_replies(d)) {
        eprintln!("warning: {d} may lose replies. Run: sysctl -w net.ipv4.conf.{d}.rp_filter=2");
    }
    let by_link = ties
        .into_iter()
        .map(|(l, d)| Ok((l, CentreLink::new(&target, Some(&d))?)))
        .collect::<Res<Vec<_>>>()?;
    let up = Arc::new(Uplinks {
        by_link,
        any: CentreLink::new(&target, None)?,
    });
    for i in 0..up.by_link.len() {
        let (n, up) = (node.clone(), up.clone());
        watch.every("link to 112", Duration::from_secs(3), move || {
            let (link, centre) = &up.by_link[i];
            let result = centre.ping();
            let mut n = lock(&n);
            match result {
                Ok(rtt) => n.links.measured(*link, rtt, now()),
                Err(_) => n.links.probe(*link, false, now()),
            }
        })?;
    }
    if up.by_link.iter().any(|(l, _)| *l == Link::Cellular) {
        let n = node.clone();
        watch.every("modem", Duration::from_secs(10), move || {
            let detail = health::modem();
            lock(&n).links.describe(Link::Cellular, detail);
        })?;
    }
    // Several at once, because each waits for a satellite round trip.
    for worker in 0..4 {
        let (n, up, mut last) = (node.clone(), up.clone(), None);
        watch.every("upload", Duration::from_millis(200), move || {
            upload(&n, &up, (worker == 0).then_some(&mut last));
        })?;
    }
    Ok(())
}

/// The mesh radio, and the clockwork that repeats alerts.
fn start_radio(args: &Args, watch: &Watch, node: &SharedNode) -> Res<()> {
    let radio = args.get("--mesh").map(UdpSocket::bind).transpose()?;
    let lora = lora::Choice::read(args)?;
    if radio.is_some() && lora.is_some() {
        return Err("give --mesh or --lora, not both".into());
    }
    let fitted = lora.is_some();
    if let Some(l) = lora {
        l.start(watch, node)?;
    }
    let peers: Vec<SocketAddr> = args
        .all("--peer")
        .into_iter()
        .map(str::parse)
        .collect::<Result<_, _>>()?;
    if let Some(s) = &radio {
        lock(node).links.force(Link::Mesh, Some(true));
        // Woken now and then, to show that it still listens.
        s.set_read_timeout(Some(Duration::from_secs(1)))?;
        let (s, n) = (s.try_clone()?, node.clone());
        let mut buf = [0u8; 512];
        watch.every("mesh radio", Duration::ZERO, move || {
            match s.recv_from(&mut buf) {
                Ok((len, _)) => {
                    warn("mesh", lock(&n).on_frame(&buf[..len], now()));
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        })?;
    }
    let n = node.clone();
    watch.every("tick", Duration::from_millis(100), move || {
        let frames: Vec<Vec<u8>> = {
            let mut n = lock(&n);
            warn("tick", n.tick(now()));
            if fitted {
                return; // the radio fetches its frames itself
            }
            if radio.is_none() {
                n.clear_radio();
            }
            (0..8).map_while(|_| n.next_frame(now())).collect()
        };
        if let Some(s) = &radio {
            for (f, p) in frames
                .iter()
                .flat_map(|f| peers.iter().map(move |p| (f, p)))
            {
                warn("mesh send", s.send_to(f, p));
            }
        }
    })?;
    Ok(())
}

fn unit_sites(args: &Args, keys: &Path, node: SharedNode) -> Res<Vec<Site>> {
    let app = App::new(node, args.get("--public-url"));
    let mut sites = vec![Site {
        name: "SOS page",
        open: true,
        limit: PUBLIC,
        addr: args.get("--public").unwrap_or("0.0.0.0:8080").into(),
        tls: false,
        routes: public(app.clone(), false),
    }];
    if let Some(a) = args.get("--public-tls") {
        sites.push(Site {
            name: "SOS page",
            open: true,
            limit: PUBLIC,
            addr: a.into(),
            tls: true,
            routes: public(app.clone(), true),
        });
    }
    if args.get("--sensor-list").is_some() {
        let addr: SocketAddr = args.get("--sensors").unwrap_or("127.0.0.1:8082").parse()?;
        if !addr.ip().is_loopback() {
            return Err("--sensors must be an address on this machine".into());
        }
        sites.push(Site {
            name: "Sensors",
            open: false,
            limit: PRIVATE,
            addr: addr.to_string(),
            tls: false,
            routes: sensor_intake(app.clone()),
        });
    }
    let mut consoles = args.all("--ops");
    if consoles.is_empty() {
        consoles.push("127.0.0.1:8081");
    }
    for a in consoles {
        sites.push(Site {
            name: "Console",
            open: false,
            limit: PRIVATE,
            addr: a.into(),
            tls: args.get("--tls-cert").is_some(),
            routes: operator(app.clone(), operators(keys)?),
        });
    }
    Ok(sites)
}

pub fn serve(args: &Args) -> Res<()> {
    let keys = PathBuf::from(args.need("--keys")?);
    let node = Arc::new(Mutex::new(load_node(args, &keys)?));
    let watch = Watch::default();
    if let Some(t) = training() {
        println!(
            "TRAINING  the clock runs {} times faster, and every warning is an exercise",
            t.speed
        );
        lock(&node).training = true;
    }
    for start in [
        start_upkeep,
        start_sensing,
        cameras::start,
        power::start,
        start_cell5g,
        start_uplinks,
        start_radio,
    ] {
        start(args, &watch, &node)?;
    }
    let vhf = radio::start(args, &watch, &node)?;
    let done = run(args, unit_sites(args, &keys, node)?, &watch);
    if let Some(r) = vhf {
        r.silence();
    }
    done
}

pub fn centre(args: &Args) -> Res<()> {
    let keys = PathBuf::from(args.need("--keys")?);
    let data = PathBuf::from(args.need("--data")?);
    fs::create_dir_all(&data)?;
    let sign = signing_key(keys.join("centre-sign.key"))?;
    let open = StaticSecret::from(*read_key(&keys.join("centre-open.key"), ask)?);
    let ring = Keyring::load(&keys.join("keyring.json"))?;
    let c = Centre::new(open_store(&data.join("centre.db"))?, ring, sign, open)
        .ok_or("the centre's key is not listed in keyring.json")?;
    let c = Arc::new(Mutex::new(c));
    let site = |name, flag, default: &str, routes| Site {
        name,
        open: false,
        limit: INTAKE,
        addr: args.get(flag).unwrap_or(default).into(),
        tls: args.get("--tls-cert").is_some(),
        routes,
    };
    let sites = vec![
        site("Intake", "--intake", "0.0.0.0:8443", intake(c.clone())),
        site(
            "Desk",
            "--desk",
            "127.0.0.1:8444",
            desk(c, operators(&keys)?),
        ),
    ];
    run(args, sites, &Watch::default())
}
