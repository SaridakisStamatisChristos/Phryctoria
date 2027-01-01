#!/usr/bin/env python3
"""End-to-end test of the responders' 5G cell, with no connection to the outside.

Runs the unit, the real Open5GS core, and UERANSIM's simulated base station and
phones. Everything above the radio wave is real: SIM check, encryption, sessions
and data. The unit and the phones sit in separate network namespaces, so the only
way from a phone to the unit is through the 5G network.

    deploy/cell5g/build.sh                   (once; also needs MongoDB)
    cargo build --release
    sudo MONGOD=/path/to/mongod python3 tests/cell5g/run.py

With GNB=/path/to/gnb (srsRAN Project or OCUDU, built with ZeroMQ) and
SRSUE=/path/to/srsue, a shorter test runs the real base station with the settings
this program writes. The full 5G waveform then travels between base station and
phone as numbers over a cable, in place of an antenna. With four processors or
fewer, build the base station with small-machine.patch.
"""
import json, os, shutil, signal, subprocess, sys, tempfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
UNIT = ROOT / "target/release/phryktoria"
CORE = Path(os.environ.get("OPEN5GS", "/opt/open5gs")) / "bin"
SIMULATOR = Path(os.environ.get("UERANSIM", "/opt/src/UERANSIM")) / "build"
MONGOD = os.environ.get("MONGOD") or shutil.which("mongod")
W = Path(tempfile.mkdtemp(prefix="cell5g-"))
IN, OUT = f"p5-unit-{os.getpid()}", f"p5-phone-{os.getpid()}"
env = dict(os.environ)
GNB, SRSUE = os.environ.get("GNB"), os.environ.get("SRSUE")
if SRSUE:  # its radio plug-in sits elsewhere in the build folder
    env["LD_LIBRARY_PATH"] = str(Path(SRSUE).resolve().parents[2] / "lib/src/phy/rf")
STEPS = 5 if GNB else 11
procs, passed = [], 0


def sh(cmd, ok=True):
    r = subprocess.run(cmd, shell=isinstance(cmd, str), capture_output=True, text=True, cwd=W, env=env)
    if ok and r.returncode:
        raise SystemExit(f"FAILED: {cmd}\n{r.stdout}{r.stderr}")
    return r.stdout


def start(name, cmd, ns=IN):
    log = open(W / f"{name}.log", "w")
    p = subprocess.Popen(["ip", "netns", "exec", ns, *map(str, cmd)], stdout=log, stderr=log, cwd=W, env=env,
                         start_new_session=True)
    procs.append(p)
    return p


def stop(p):
    try:
        os.killpg(p.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    p.wait()


def log(name):
    f = W / f"{name}.log"
    return f.read_text(errors="replace") if f.exists() else ""


def wait(what, ok, limit=40):
    end = time.monotonic() + limit
    while time.monotonic() < end:
        if ok():
            return
        time.sleep(0.2)
    raise SystemExit(f"FAILED, timed out: {what}\nLogs are in {W}")


def step(text):
    global passed
    passed += 1
    print(f"ok {passed:2}  {text}", flush=True)


def curl(ns, *args):
    """Return (status code, body). Code 0 means no answer."""
    cmd = ["ip", "netns", "exec", ns, "curl", "-s", "-m", "4", "--noproxy", "*", "-w", "\n%{http_code}", *args]
    r = subprocess.run(cmd, capture_output=True, text=True)
    body, _, code = r.stdout.rpartition("\n")
    return int(code or 0), body


def console(path, body=None, ns=IN, via=None):
    host = "10.45.0.1" if via else "127.0.0.1"
    args = ["--cacert", str(W / "keys/tls.crt"), "-H", f"Authorization: Bearer {token}"]
    if via:
        args += ["--interface", via]
    if body is not None:
        args += ["-H", "Content-Type: application/json", "-d", json.dumps(body)]
    code, text = curl(ns, *args, f"https://{host}:8081{path}")
    return code, json.loads(text) if code == 200 else text


def cell():
    code, s = console("/api/snapshot")
    return s["cell5g"] if code == 200 else {}


def phone(name, card, **change):
    """A simulated phone holding a SIM."""
    plmn = change.get("home", "999-70").split("-")
    ciphers = change.get("ciphers", True)
    c = {
        "supi": "imsi-" + card["imsi"], "mcc": plmn[0], "mnc": plmn[1], "protectionScheme": 1,
        "homeNetworkPublicKey": card["hide_key"], "homeNetworkPublicKeyId": card["hide_key_id"],
        "routingIndicator": "0000", "key": card["k"], "op": card["opc"], "opType": "OPC", "amf": "8000",
        "imei": "356938035643803", "imeiSv": "4370816125816151", "gnbSearchList": ["10.9.0.1"],
        "tunNetmask": "255.255.0.0", "useNamespace": False, "nsNamePrefix": "x",
        "uacAic": {"mps": False, "mcs": False},
        "uacAcc": {"normalClass": 0, **{f"class{n}": False for n in range(11, 16)}},
        "sessions": [{"type": "IPv4", "apn": card["network"], "slice": {"sst": 1}}],
        "configured-nssai": [{"sst": 1}], "default-nssai": [{"sst": 1}],
        "integrity": {"IA1": True, "IA2": True, "IA3": True},
        "ciphering": {"EA1": ciphers, "EA2": ciphers, "EA3": ciphers},
        "integrityMaxRate": {"uplink": "full", "downlink": "full"},
    }
    (W / f"{name}.yaml").write_text(json.dumps(c))  # JSON is valid YAML
    return start(name, [SIMULATOR / "nr-ue", "-c", W / f"{name}.yaml"], OUT)


# srsUE handles one simple kind of cell; the extra cell settings describe it.
RADIO = """ru_sdr:
  device_driver: zmq
  device_args: tx_port=tcp://10.9.0.1:2000,rx_port=tcp://10.9.0.2:2001,base_srate=11.52e6
  srate: 11.52
  tx_gain: 75
  rx_gain: 75
cell_cfg:
  pdcch:
    common: { ss0_index: 0, coreset0_index: 6 }
    dedicated: { ss2_type: common, dci_format_0_1_and_1_1: false }
  prach: { prach_config_index: 1 }
  pdsch: { mcs_table: qam64 }
  pusch: { mcs_table: qam64 }
"""


def waveform_phone(card, ciphers="1,2,3"):
    (W / "srsue.conf").write_text(f"""[rf]
freq_offset = 0
tx_gain = 50
rx_gain = 40
srate = 11.52e6
nof_antennas = 1
device_name = zmq
device_args = tx_port=tcp://10.9.0.2:2001,rx_port=tcp://10.9.0.1:2000,base_srate=11.52e6
[rat.eutra]
dl_earfcn = 2850
nof_carriers = 0
[rat.nr]
bands = 3
nof_carriers = 1
max_nof_prb = 52
nof_prb = 52
[log]
all_level = info
filename = {W}/srsue-full.log
[usim]
mode = soft
algo = milenage
opc = {card['opc']}
k = {card['k']}
imsi = {card['imsi']}
imei = 353490069873319
[rrc]
release = 15
ue_category = 4
[nas]
apn = {card['network']}
apn_protocol = ipv4
eea = {ciphers}
""")
    return start("srsue", [SRSUE, W / "srsue.conf"], OUT)


def tunnel(name):
    lines = [l for l in log(name).splitlines() if "TUN interface[" in l]
    return lines[-1].split("TUN interface[")[1].split(",")[0] if lines else None


signal.signal(signal.SIGTERM, lambda *_: sys.exit("stopped"))
try:
    if not MONGOD:
        raise SystemExit("set MONGOD to a mongod program")
    # Two sealed networks, joined by one cable that stands for the radio wave.
    for ns in (IN, OUT):
        sh(f"ip netns add {ns} && ip -n {ns} link set lo up")
    sh(f"ip -n {IN} link add air type veth peer name air netns {OUT}")
    for ns, a in ((IN, "10.9.0.1/24"), (OUT, "10.9.0.2/24")):
        sh(f"ip -n {ns} addr add {a} dev air && ip -n {ns} link set air up")
    sh(f"ip netns exec {IN} {ROOT}/deploy/cell5g/net.sh 10.45.0.1/16 8081")

    if subprocess.run(["ip", "netns", "exec", IN, "python3", "-c", "import socket; socket.socket(2, 1, 132)"],
                      capture_output=True).returncode:
        sh(["cc", "-shared", "-fPIC", "-O2", "-o", str(W / "sctp.so"), str(HERE / "sctp_over_tcp.c"), "-ldl"])
        env["LD_PRELOAD"] = str(W / "sctp.so")
        print("note: this kernel has no SCTP, so the test carries it over TCP")

    # Set the network up with the unit's own commands.
    sh([UNIT, "init", "keys", "--demo", "--host", "10.45.0.1"])
    token = next(json.dumps(l)[1:-1].split("shown once: ")[1].strip()
                 for l in sh([UNIT, "operator", "--keys", "keys", "--name", "Test"]).splitlines() if "shown once: " in l)
    sh([UNIT, "cell5g", "init", "cell", "--plmn", "999-70",
        *(["--band", "3", "--arfcn", "368500", "--width", "10", "--scs", "15"] if GNB else
          ["--band", "78", "--arfcn", "632628"])])
    (W / "radio.yaml").write_text(RADIO + f"log: {{ filename: {W}/gnb-full.log, all_level: info }}\n")
    (W / "db").mkdir()
    start("mongod", [MONGOD, "--dbpath", W / "db", "--bind_ip", "127.0.0.1", "--nounixsocket"])
    db = lambda *a: sh(["ip", "netns", "exec", IN, UNIT, "cell5g", *a])
    wait("SIM database", lambda: "Waiting for connections" in log("mongod"))
    cards = []
    for holder in ("Fire service 12", "Ambulance 3", "Coastguard 5"):
        imsi = db("issue", "cell", "--holder", holder).split()[0]
        cards.append(json.loads((W / f"cell/card-{imsi}.json").read_text()))
    assert len({c["k"] for c in cards}) == 3 and "Ambulance 3" in db("list")
    assert (W / f"cell/card-{imsi}.json").stat().st_mode & 0o077 == 0
    step("SIMs issued, each with its own secrets")

    for part in ("nrf", "scp", "udr", "udm", "ausf", "pcf", "bsf", "nssf", "upf", "smf"):
        start(part, [CORE / f"open5gs-{part}d", "-c", W / "cell/core.yaml"])
        time.sleep(0.3)

    gnb = {"mcc": "999", "mnc": "70", "nci": "0x000000010", "idLength": 32, "tac": 1, "linkIp": "10.9.0.1",
           "ngapIp": "127.0.0.60", "gtpIp": "127.0.0.60", "amfConfigs": [{"address": "127.0.0.5", "port": 38412}],
           "slices": [{"sst": 1}], "ignoreStreamIds": True, "cellAccessType": "nr"}
    (W / "gnb.yaml").write_text(json.dumps(gnb))
    station = f"{GNB} -c {W}/cell/gnb.yaml -c {W}/radio.yaml" if GNB else f"{SIMULATOR}/nr-gnb -c {W}/gnb.yaml"
    # Stands in for deploy/cell5g/switch.sh, which uses systemd.
    (W / "switch").write_text(f"""#!/bin/sh
for p in gnb amf; do [ -f {W}/$p.pid ] && kill -9 $(cat {W}/$p.pid) 2>/dev/null; rm -f {W}/$p.pid; done
[ "$1" = on ] || exit 0
setsid {CORE}/open5gs-amfd -c {W}/cell/core.yaml >>{W}/amf.log 2>&1 & echo $! >{W}/amf.pid
sleep 2
setsid {station} >>{W}/gnb.log 2>&1 & echo $! >{W}/gnb.pid
""")
    (W / "switch").chmod(0o755)
    start("unit", [UNIT, "serve", "--keys", "keys", "--key", "keys/unit-1.key", "--data", "data",
                   "--tls-cert", "keys/tls.crt", "--tls-key", "keys/tls.key", "--public", "0.0.0.0:8080",
                   "--ops", "127.0.0.1:8081", "--ops", "10.45.0.1:8081", "--cell5g-switch", W / "switch",
                   "--battery-path", W / "none"])
    wait("console", lambda: console("/api/snapshot")[0] == 200)
    time.sleep(3)
    assert not cell()["on_air"] and not (W / "gnb.pid").exists()
    step("The unit starts with the transmitter off")

    console("/api/cell5g", {"on": True})
    wait("cell on air", lambda: cell().get("on_air"))
    step("The operator switches the cell on")

    if GNB:
        waveform_phone(cards[0])
        wait("phone joins over the waveform", lambda: "PDU Session Establishment successful" in log("srsue"), 120)
        wait("phone counted", lambda: cell()["phones"] == 1)
        secure = curl(IN, "http://127.0.0.5:9090/ue-info?page=-1")[1]
        assert '"nea2"' in secure and '"nia2"' in secure, secure
        step("A phone joins the real base station, encrypted, over the full 5G waveform")
        assert console("/api/snapshot", ns=OUT, via="tun_srsue")[0] == 200
        step("The phone opens the console through the real base station")
    else:
        fire = phone("fire", cards[0])
        wait("phone gets a session", lambda: tunnel("fire"))
        wait("phone counted", lambda: cell()["phones"] == 1)
        amf = log("amf")
        assert "suci-0-999-70-0000-1-1-" in amf, "SIM number was not hidden"
        step("A responder's phone joins with its SIM number hidden on the air")

        dev = tunnel("fire")
        assert curl(OUT, "--interface", dev, "--cacert", f"{W}/keys/tls.crt", "https://10.45.0.1:8081/api/snapshot")[0] == 401
        assert console("/api/snapshot", ns=OUT, via=dev)[0] == 200
        call = {"id": "ab" * 16, "need": "trapped", "people": 2, "text": "5G"}
        assert console("/api/reports", call, ns=OUT, via=dev)[0] == 200
        assert any(r["id"] == call["id"] for r in console("/api/snapshot")[1]["reports"])
        step("The phone opens the console over 5G and files a report, with no outside connection")

        ambulance = phone("ambulance", cards[1])
        wait("second phone", lambda: tunnel("ambulance") and cell()["phones"] == 2)
        other = next(l for l in log("ambulance").splitlines() if "TUN interface[" in l).split(", ")[1].split("]")[0]
        blocked = ["http://10.45.0.1:8080/", "http://10.45.0.1:7777/", f"http://{other}/", "http://192.0.2.1/"]
        assert all(curl(OUT, "--interface", dev, "-m", "2", u)[0] == 0 for u in blocked)
        step("Phones cannot reach the rest of the unit, or go outside through it")

        clone = phone("clone", {**cards[2], "k": "00" * 16})
        wait("clone refused", lambda: "AUTHENTICATION" in log("clone").upper() and "ail" in log("clone"))
        time.sleep(3)
        assert not tunnel("clone") and cell()["phones"] == 2
        stop(clone)
        step("A copied SIM number with the wrong secret is refused")

        clear = phone("clear", cards[2], ciphers=False)
        wait("unencrypted phone refused", lambda: "Registration failed" in log("clear"))
        assert not tunnel("clear")
        stop(clear)
        step("A phone that offers no encryption is refused")

        public = phone("public", {**cards[2], "imsi": "202010000000001"}, home="202-01")
        wait("stranger refused", lambda: "Registration failed" in log("public"), 60)
        assert "PLMN_NOT_ALLOWED" in log("public") and "SERVICES_NOT_ALLOWED" not in log("public"), log("public")
        stop(public)
        step("A member of the public's phone is told to look elsewhere, and its SIM stays valid")

        console("/api/health", {"battery": 12})
        wait("cell gives way", lambda: not cell()["on_air"])
        assert cell()["wanted"]
        console("/api/health", {"battery": 80})
        wait("cell returns", lambda: cell()["on_air"])
        step("The cell goes off when the battery is low, and returns when it recovers")

        stop(fire), stop(ambulance)
        db("stop", "--imsi", cards[0]["imsi"])
        console("/api/cell5g", {"on": False})
        wait("off", lambda: not cell()["on_air"])
        console("/api/cell5g", {"on": True})
        wait("on", lambda: cell()["on_air"])
        lost = phone("lost", cards[0])
        wait("stopped SIM refused", lambda: "Registration failed" in log("lost"))
        good = phone("good", cards[1])
        wait("other SIM still works", lambda: tunnel("good"))
        assert not tunnel("lost")
        step("A stopped SIM is refused while the others still work")
    print("PASSED")
finally:
    for p in procs:
        stop(p)
    for f in W.glob("*.pid"):
        subprocess.run(["kill", "-9", f.read_text().strip()], capture_output=True)
    for ns in (IN, OUT):
        subprocess.run(["ip", "netns", "del", ns], capture_output=True)
    if sys.exc_info()[0] is None and passed == STEPS:
        shutil.rmtree(W, ignore_errors=True)
