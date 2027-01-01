//! Runs the real program: kills it without warning while people file reports, and
//! joins two units and a 112 centre into one working system over TLS.
//!
//! The kill test proves crash safety. Loss of mains power also needs a test on
//! the real disk, because only hardware can show that the drive obeys a flush.

use serde_json::{json, Value};
use socket2::{Domain, Socket, Type};
use std::{
    collections::HashSet,
    io::{ErrorKind, Read, Write},
    net::{SocketAddr, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

const BIN: &str = env!("CARGO_BIN_EXE_phryktoria");

/// Stops the program when a test ends, also when it fails.
struct Proc(Child);
impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(Clone)]
struct Web {
    agent: ureq::Agent,
    token: String,
}
impl Web {
    fn new(dir: &Path, token: &str) -> Self {
        let pem = std::fs::read(dir.join("keys/tls.crt")).unwrap();
        let cert = ureq::tls::Certificate::from_pem(&pem).unwrap();
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::new_with_certs(&[cert]))
            .build();
        let c = ureq::Agent::config_builder()
            .tls_config(tls)
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(10)))
            .build();
        Self {
            agent: c.into(),
            token: token.into(),
        }
    }
    fn get(&self, url: &str) -> Option<(u16, Value)> {
        let r = self
            .agent
            .get(url)
            .header("authorization", format!("Bearer {}", self.token))
            .call();
        Self::read(r)
    }
    fn post(&self, url: &str, body: Value) -> Option<(u16, Value)> {
        let r = self
            .agent
            .post(url)
            .header("authorization", format!("Bearer {}", self.token))
            .content_type("application/json")
            .send(body.to_string());
        Self::read(r)
    }
    fn read(r: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Option<(u16, Value)> {
        let mut r = r.inspect_err(|e| eprintln!("{e}")).ok()?;
        let text = r.body_mut().read_to_string().ok()?;
        Some((
            r.status().as_u16(),
            serde_json::from_str(&text).unwrap_or(Value::Null),
        ))
    }
}

/// Post from an address of its own, as each phone on the Wi-Fi has. Returns the status.
fn post_from(from: [u8; 4], port: u16, path: &str, body: &Value) -> Option<u16> {
    let s = Socket::new(Domain::IPV4, Type::STREAM, None).ok()?;
    s.bind(&SocketAddr::from((from, 0)).into()).ok()?;
    s.connect(&SocketAddr::from(([127, 0, 0, 1], port)).into())
        .ok()?;
    let mut s = TcpStream::from(s);
    s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    let body = body.to_string();
    write!(
        s,
        "POST {path} HTTP/1.1\r\nhost: unit\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
    .ok()?;
    let mut answer = String::new();
    s.read_to_string(&mut answer).ok()?;
    answer.split(' ').nth(1)?.parse().ok()
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}
fn local(port: u16) -> String {
    format!("127.0.0.1:{port}")
}
fn run(args: &[&str], dir: &Path) -> String {
    let out = Command::new(BIN)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
/// Create keys and return the operator's token.
fn init(dir: &Path) -> String {
    let out = run(&["init", "keys", "--demo"], dir);
    out.lines()
        .find_map(|l| l.split_once("shown once: "))
        .unwrap()
        .1
        .trim()
        .to_owned()
}
fn start(dir: &Path, args: &[String], ready: u16) -> Proc {
    let c = Command::new(BIN)
        .args(args)
        .current_dir(dir)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let p = Proc(c);
    wait("start", || {
        std::net::TcpStream::connect(local(ready)).is_ok()
    });
    p
}
fn unit(n: u8, public: u16, ops: u16, more: &[&str]) -> Vec<String> {
    let (key, data) = (format!("keys/unit-{n}.key"), format!("data-{n}"));
    let base = [
        "serve",
        "--keys",
        "keys",
        "--key",
        &key,
        "--data",
        &data,
        "--public",
        &local(public),
        "--ops",
        &local(ops),
    ]
    .map(String::from);
    base.into_iter()
        .chain(more.iter().map(ToString::to_string))
        .collect()
}
fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    for _ in 0..600 {
        if ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("timed out: {what}");
}

#[test]
fn no_acknowledged_report_is_lost_when_the_unit_dies() {
    const TOTAL: u32 = 1000;
    let dir = tempfile::tempdir().unwrap();
    let web = Web::new(dir.path(), &init(dir.path()));
    let (p, o, intake, desk) = (free_port(), free_port(), free_port(), free_port());
    let centre_url = format!("https://localhost:{intake}");
    let args = unit(
        1,
        p,
        o,
        &["--centre", &centre_url, "--centre-cert", "keys/tls.crt"],
    );
    let next = Arc::new(AtomicU32::new(1));
    let acked = Arc::new(Mutex::new(HashSet::new()));
    let mut live = start(dir.path(), &args, o);
    let people: Vec<_> = (0..16)
        .map(|_| {
            let (next, acked) = (next.clone(), acked.clone());
            std::thread::spawn(move || loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                if n > TOTAL {
                    break;
                }
                let id = format!("{n:032x}");
                // Like the page, keep trying with the same id until it is accepted.
                let body = json!({ "id": id, "need": "medical", "people": 3, "text": format!("δοκιμή {n}") });
                let phone = [127, 1, (n >> 8) as u8, n as u8];
                while !matches!(post_from(phone, p, "/api/sos", &body), Some(200 | 201)) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                acked.lock().unwrap().insert(id);
            })
        })
        .collect();
    for at in [150, 350, 550, 750] {
        wait("progress", || acked.lock().unwrap().len() >= at);
        drop(live); // SIGKILL: no chance to clean up
        let before: Vec<String> = acked.lock().unwrap().iter().cloned().collect();
        live = start(dir.path(), &args, o);
        for id in before {
            let got = web.get(&format!("http://{}/api/sos/{id}", local(p)));
            assert_eq!(got.map(|r| r.0), Some(200), "lost {id}");
        }
    }
    people.into_iter().for_each(|t| t.join().unwrap());
    assert_eq!(acked.lock().unwrap().len(), TOTAL as usize);

    // Now the 112 centre comes up. It is killed once too. Every report must
    // arrive exactly once.
    let tls = ["--tls-cert", "keys/tls.crt", "--tls-key", "keys/tls.key"].map(String::from);
    let mut c: Vec<String> = ["centre", "--keys", "keys", "--data", "centre"]
        .map(String::from)
        .into();
    c.extend([
        "--intake".into(),
        local(intake),
        "--desk".into(),
        local(desk),
    ]);
    c.extend(tls);
    let ids = || -> Vec<String> {
        let s = web
            .get(&format!("https://localhost:{desk}/api/snapshot"))
            .map(|r| r.1)
            .unwrap_or_default();
        let list = s["reports"].as_array().cloned().unwrap_or_default();
        list.iter()
            .filter_map(|r| Some(r["id"].as_str()?.to_owned()))
            .collect()
    };
    let centre = start(dir.path(), &c, desk);
    web.post(
        &format!("http://{}/api/links", local(o)),
        json!({ "link": "terrestrial", "up": true }),
    )
    .unwrap();
    wait("first reports", || ids().len() > 100);
    drop(centre);
    let _centre = start(dir.path(), &c, desk);
    wait("delivery", || ids().len() >= TOTAL as usize);
    let got: HashSet<String> = ids().into_iter().collect();
    assert_eq!(&got, &*acked.lock().unwrap());
}

#[test]
fn a_whole_system_works_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let web = Web::new(dir.path(), &init(dir.path()));
    let q: Vec<u16> = (0..10).map(|_| free_port()).collect();
    let (intake, desk) = (q[6], q[7]);
    let tls = ["--tls-cert", "keys/tls.crt", "--tls-key", "keys/tls.key"];
    let mut c: Vec<String> = ["centre", "--keys", "keys", "--data", "centre"]
        .map(String::from)
        .into();
    c.extend([
        "--intake".into(),
        local(intake),
        "--desk".into(),
        local(desk),
    ]);
    c.extend(tls.map(String::from));
    let _c = start(dir.path(), &c, desk);

    // Unit 1 reaches 112 by itself, found by its probe. Unit 2 has only the mesh.
    let probe = format!("satellite_broadband=127.0.0.1:{intake}");
    let url = format!("https://localhost:{intake}");
    let (m1, m2) = (local(q[4]), local(q[5]));
    let _a = start(
        dir.path(),
        &unit(
            1,
            q[0],
            q[1],
            &[
                "--mesh",
                &m1,
                "--peer",
                &m2,
                "--centre",
                &url,
                "--centre-cert",
                "keys/tls.crt",
                "--probe",
                &probe,
                "--sensor-list",
                concat!(env!("CARGO_MANIFEST_DIR"), "/deploy/sensors.example.json"),
                "--sensors",
                &local(q[9]),
            ],
        ),
        q[1],
    );
    let secure = local(q[8]);
    let extra = [
        "--mesh",
        &m2,
        "--peer",
        &m1,
        "--public-tls",
        &secure,
        "--public-url",
        "https://unit.example/",
    ];
    let _b = start(
        dir.path(),
        &unit(2, q[2], q[3], &[&extra[..], &tls].concat()),
        q[3],
    );
    let ops_b = format!("https://localhost:{}", q[3]);

    // An alert entered on unit 1 shows on unit 2, over the page with a certificate.
    let hex = run(
        &["sign", "--key", "keys/national.key", "--at", "38.05,23.80"],
        dir.path(),
    );
    let order = |url: String, hex: &str| {
        web.post(&format!("{url}/api/orders"), json!({ "hex": hex.trim() }))
            .unwrap()
    };
    assert_eq!(
        order(format!("http://{}", local(q[1])), &hex).1["outcome"],
        "new"
    );
    let status = || {
        web.get(&format!("https://localhost:{}/api/status", q[8]))
            .unwrap()
            .1
    };
    wait("alert on unit 2", || {
        status()["alerts"][0]["alert"]["hazard"] == "wildfire"
    });
    // A sensor alarm posted by the LoRaWAN server reaches the 112 desk.
    let cs: Value = serde_json::from_str(include_str!("chirpstack.json")).unwrap();
    let mut up = cs["up"].clone();
    up.as_object_mut().unwrap().remove("time"); // the sample has a fixed date
    for _ in 0..2 {
        let r = web.post(&format!("http://{}/?event=up", local(q[9])), up.clone());
        assert_eq!(r.unwrap().0, 200);
    }
    wait("sensor alarm at 112", || {
        let s = web.get(&format!("https://localhost:{desk}/api/snapshot"));
        s.is_some_and(|r| r.1["reports"][0]["need"] == "hazard")
    });
    // Plain HTTP sends people to the address where their phone can share a position.
    assert_eq!(web.get(&format!("http://{}/", local(q[2]))).unwrap().0, 307);

    // An SOS on unit 2 crosses the mesh, reaches 112, and the answer comes back.
    let id = "ab".repeat(16);
    let sos = format!("https://localhost:{}/api/sos", q[8]);
    assert_eq!(
        web.post(
            &sos,
            json!({ "id": id, "need": "trapped", "text": "Υπόγειο" })
        )
        .unwrap()
        .0,
        201
    );
    let state = || web.get(&format!("{sos}/{id}")).unwrap().1;
    wait("delivery", || state()["state"] == "delivered");
    let answer = format!("https://localhost:{desk}/api/reports/{id}/answer");
    assert_eq!(
        web.post(&answer, json!({ "note": "Ερχόμαστε" })).unwrap().1["recorded"],
        true
    );
    wait("answer", || state()["note"] == "Ερχόμαστε");

    // A lost officer key is shut out everywhere.
    let ring: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("keys/keyring.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(ring[1]["holder"], "Officer A");
    let keys = || {
        web.get(&format!("{ops_b}/api/snapshot")).unwrap().1["keys"]
            .as_array()
            .unwrap()
            .clone()
    };
    let target = keys().iter().find(|k| k["holder"] == "Officer A").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let hex = run(
        &["revoke", "--key", "keys/national.key", "--target", &target],
        dir.path(),
    );
    order(format!("http://{}", local(q[1])), &hex);
    wait("revocation on unit 2", || {
        !keys().iter().any(|k| k["id"] == target.as_str())
    });

    // Doors that must stay shut.
    let nobody = Web {
        token: "wrong".into(),
        ..web.clone()
    };
    assert_eq!(nobody.get(&format!("{ops_b}/api/snapshot")).unwrap().0, 401);
    assert_eq!(
        nobody
            .get(&format!("https://localhost:{desk}/api/snapshot"))
            .unwrap()
            .0,
        401
    );
    assert_eq!(
        web.get(&format!("https://localhost:{intake}/v1/receipts?since=0"))
            .unwrap()
            .0,
        401
    );
    assert_eq!(
        web.get(&format!("https://localhost:{}/api/snapshot", q[8]))
            .unwrap()
            .0,
        307,
        "not on the public side"
    );
}

#[test]
fn private_keys_are_encrypted_and_the_console_stays_off_open_networks() {
    let dir = tempfile::tempdir().unwrap();
    let cmd = |pass: &str, args: &[&str]| {
        Command::new(BIN)
            .args(args)
            .env("PHRYKTORIA_PASSPHRASE", pass)
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    assert!(!cmd("short", &["init", "keys"]).status.success());
    assert!(cmd("a long passphrase", &["init", "keys"]).status.success());
    let text = std::fs::read_to_string(dir.path().join("keys/national.key")).unwrap();
    assert!(text.starts_with("phk1:"));
    let sign = ["sign", "--key", "keys/national.key", "--at", "38.05,23.80"];
    assert!(!cmd("another passphrase", &sign).status.success());
    assert!(cmd("a long passphrase", &sign).status.success());
    let open = [
        "serve",
        "--keys",
        "keys",
        "--key",
        "keys/unit-1.key",
        "--data",
        "d",
        "--public",
        "127.0.0.1:0",
        "--ops",
        "0.0.0.0:0",
    ];
    let out = cmd("", &open);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("needs --tls-cert"));
}

/// Whether the other side has not hung up. The socket must not block.
fn still_open(mut s: &TcpStream) -> bool {
    matches!(s.read(&mut [0]), Err(e) if e.kind() == ErrorKind::WouldBlock)
}

/// The open Wi-Fi and the officers' console share one program. Someone who opens
/// every connection he can, or sends without end, must not stop the others.
#[test]
fn the_open_page_cannot_starve_the_console() {
    let dir = tempfile::tempdir().unwrap();
    let web = Web::new(dir.path(), &init(dir.path()));
    let (p, o) = (free_port(), free_port());
    let args = unit(1, p, o, &[]);
    let _live = start(dir.path(), &args, o);
    let console = format!("http://localhost:{o}/api/snapshot");
    assert_eq!(web.get(&console).map(|r| r.0), Some(200));

    // One address that says nothing, on ten times the connections it may have.
    let idle: Vec<_> = (0..160)
        .filter_map(|_| TcpStream::connect(local(p)).ok())
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let held = idle
        .iter()
        .filter(|s| {
            s.set_nonblocking(true).unwrap();
            still_open(s)
        })
        .count();
    assert!(held <= 16, "{held} silent connections are open");
    assert_eq!(web.get(&console).map(|r| r.0), Some(200));
    let sos = |from: [u8; 4], n: u32| {
        let body = json!({ "id": format!("{n:032x}"), "need": "medical", "people": 1, "text": "" });
        post_from(from, p, "/api/sos", &body)
    };
    assert!(
        matches!(sos([127, 2, 0, 1], 1), Some(200 | 201)),
        "another phone still gets through"
    );

    // Silence does not hold a place for ever.
    wait("the silent ones to be dropped", || {
        !idle.iter().any(still_open)
    });

    // A flood from one address is cut off; the next phone is heard.
    let answers: Vec<_> = (100..170).map(|n| sos([127, 2, 0, 2], n)).collect();
    let taken = answers
        .iter()
        .filter(|a| matches!(a, Some(200 | 201)))
        .count();
    assert_eq!(taken, 60);
    assert_eq!(answers.last(), Some(&Some(429)));
    assert!(matches!(sos([127, 2, 0, 3], 200), Some(200 | 201)));
}

/// Under systemd the unit says when it is ready and that it still works.
#[cfg(target_os = "linux")]
#[test]
fn systemd_hears_from_the_running_unit() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let path = dir.path().join("notify");
    let ear = std::os::unix::net::UnixDatagram::bind(&path).unwrap();
    ear.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let child = Command::new(BIN)
        .args(unit(1, free_port(), free_port(), &[]))
        .env("NOTIFY_SOCKET", &path)
        .current_dir(dir.path())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let _live = Proc(child);
    let mut b = [0; 64];
    let mut hear = || {
        let n = ear.recv(&mut b).unwrap();
        String::from_utf8_lossy(&b[..n]).into_owned()
    };
    assert_eq!(hear(), "READY=1");
    assert_eq!([hear(), hear()], ["WATCHDOG=1", "WATCHDOG=1"]);
}

/// A damaged file is no reason to turn people away.
#[test]
fn a_damaged_database_does_not_keep_the_unit_down() {
    let dir = tempfile::tempdir().unwrap();
    let web = Web::new(dir.path(), &init(dir.path()));
    std::fs::create_dir(dir.path().join("data-1")).unwrap();
    std::fs::write(dir.path().join("data-1/unit.db"), vec![7; 50_000]).unwrap();
    let (p, o) = (free_port(), free_port());
    let _live = start(dir.path(), &unit(1, p, o, &[]), o);
    let body = json!({ "id": format!("{:032x}", 1), "need": "medical", "people": 1, "text": "" });
    let url = format!("http://{}/api/sos", local(p));
    assert!(matches!(web.post(&url, body), Some((200 | 201, _))));
    let kept = std::fs::read_dir(dir.path().join("data-1")).unwrap();
    assert!(kept.count() > 1, "the damaged file is kept");
}
