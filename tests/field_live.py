#!/usr/bin/env python3
"""Cameras and the VHF radio with the real programs, over an invented ether.

Two units talk by sound: small stand-ins for `arecord` and `aplay` pass the sound
between them, with hiss on top, and only while the transmit button is pressed.
If Direwolf is installed, a third unit talks through it instead.
A web server plays a thermal camera on a hillside and a camera at a bridge.

    cargo build --release && python3 tests/field_live.py

Needs ffmpeg and numpy. Direwolf is optional.
"""
import http.server, io, json, os, re, shutil, socket, ssl, struct, subprocess, sys, tempfile, threading, time
import urllib.error, urllib.request
import numpy as np

BIN = os.path.abspath("target/release/phryktoria")
STEP = 4800  # a tenth of a second

SHIM = """#!{py}
import os, socket, sys
s = socket.socket(socket.AF_UNIX); s.connect({sock!r})
kind = os.path.basename(sys.argv[0]); s.sendall(f"{{kind}} {{sys.argv[sys.argv.index('-D') + 1]}}\\n".encode())
if kind == "aplay":
    while (b := sys.stdin.buffer.read(9600)): s.sendall(b)
    s.shutdown(socket.SHUT_WR); s.recv(1)
else:
    while (b := s.recv(9600)): sys.stdout.buffer.write(b); sys.stdout.buffer.flush()
"""
PTT = """#!/bin/sh
echo $1 > {state}
"""


class Ether:
    """Everyone hears what the others send while their button is pressed."""

    def __init__(self, d):
        self.d, self.out, self.on_air, self.silent = d, {}, {}, 0
        self.rng = np.random.default_rng(5)
        self.lock = threading.Lock()
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.bind(f"{d}/ether")
        self.sock.listen()
        for f in (self.accept, self.beat):
            threading.Thread(target=f, daemon=True).start()

    def pressed(self, who):
        try:
            return open(f"{self.d}/ptt-{who}").read().strip() == "on"
        except OSError:
            return False

    def accept(self):
        while True:
            c, _ = self.sock.accept()
            threading.Thread(target=self.serve, args=(c,), daemon=True).start()

    def serve(self, c):
        line = b""
        while not line.endswith(b"\n"):
            line += c.recv(1)
        kind, who = line.decode().split()
        if kind == "arecord":
            with self.lock:
                self.out[who] = c
            return
        raw = b""
        while b := c.recv(1 << 16):
            raw += b
        x = np.frombuffer(raw, "<i2").astype(float)
        done = threading.Event()
        with self.lock:
            self.on_air[who] = [x, done]
        done.wait()
        c.sendall(b"k")
        c.close()

    def beat(self):
        due = time.time()
        while True:
            due += 0.1
            time.sleep(max(0, due - time.time()))
            with self.lock:
                now = {}
                for who, s in list(self.on_air.items()):
                    now[who], s[0] = s[0][:STEP], s[0][STEP:]
                    self.silent += not self.pressed(who)
                    if not len(s[0]):
                        s[1].set()
                        del self.on_air[who]
                for who, c in list(self.out.items()):
                    x = np.zeros(STEP)
                    heard = [(k, v) for k, v in now.items() if k != who and self.pressed(k)]
                    for _, v in heard:
                        x[:len(v)] += v * 0.3
                    if heard:  # a squelch keeps the hiss away when nobody speaks
                        x += self.rng.normal(0, 2000, STEP)
                    try:
                        c.sendall(np.clip(x, -32768, 32767).astype("<i2").tobytes())
                    except OSError:
                        del self.out[who]


def hillside(fire):
    """A 16-bit thermal picture in hundredths of a kelvin."""
    p = np.full((240, 320), 27315 + 2500, np.uint16)
    p[:80] = 27315 - 500
    if fire:
        p[150:154, 240:245] = 27315 + 32000
    return b"P5\n320 240\n65535\n" + p.astype(">u2").tobytes()


def river(d, level):
    """Three seconds of film at a pier, as a stream. The marks are 0 m and 4 m."""
    rng = np.random.default_rng(3)
    wall = np.kron(rng.integers(90, 190, (60, 80)), np.ones((8, 8), int))[:480, :640]
    edge = int(480 * (0.9 - 0.8 * level / 4))
    film = b""
    for _ in range(14):
        f = wall.copy()
        f[edge:] = np.kron(rng.integers(60, 120, (120, 80)), np.ones((4, 8), int))[:480 - edge, :640]
        film += f.astype(np.uint8).tobytes()
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "gray", "-s", "640x480", "-r", "4",
                    "-i", "-", "-c:v", "mpeg2video", "-r", "25", "-q:v", "2", "-f", "mpegts", f"{d}/new.ts"], input=film, check=True)
    os.replace(f"{d}/new.ts", f"{d}/river.ts")


def main():
    d = tempfile.mkdtemp()
    os.makedirs(f"{d}/bin")
    for n in ("arecord", "aplay"):
        open(f"{d}/bin/{n}", "w").write(SHIM.format(py=sys.executable, sock=f"{d}/ether"))
    for n in ("a", "b", "c"):
        open(f"{d}/bin/ptt-{n}", "w").write(PTT.format(state=f"{d}/ptt-{n}"))
    for f in os.listdir(f"{d}/bin"):
        os.chmod(f"{d}/bin/{f}", 0o755)
    ether = Ether(d)
    env = dict(os.environ, PATH=f"{d}/bin:{os.environ['PATH']}")
    run = lambda *a: subprocess.run([BIN, *a], env=env, check=True, capture_output=True, text=True).stdout
    keys = f"{d}/keys"
    token = re.search(r"once: (\w+)", run("init", keys, "--demo", "--units", "3")).group(1)
    ctx = ssl.create_default_context(cafile=f"{keys}/tls.crt")
    tls = ["--tls-cert", f"{keys}/tls.crt", "--tls-key", f"{keys}/tls.key"]
    started = []

    def start(*a, program=BIN, **k):
        p = subprocess.Popen([program, *a], env=env, stdout=subprocess.DEVNULL, stderr=sys.stderr, **k)
        started.append(p)
        return p

    def ask(url, body=None, raw=False, auth=True):
        h = {"content-type": "application/json", **({"authorization": f"Bearer {token}"} if auth else {})}
        r = urllib.request.Request(url, json.dumps(body).encode() if body else None, h)
        try:
            with urllib.request.urlopen(r, context=ctx if url.startswith("https") else None, timeout=10) as f:
                return f.read() if raw else json.load(f)
        except urllib.error.HTTPError as e:
            raise AssertionError(e.read().decode())
        except urllib.error.URLError:
            return None

    def wait(what, f, seconds=90):
        end, t = time.time() + seconds, time.time()
        while time.time() < end:
            v = f()
            if v:
                print(f"ok   {what} ({time.time() - t:.0f} s)", flush=True)
                return v
            time.sleep(0.3)
        raise AssertionError(f"never happened: {what}")

    # ---- cameras ----
    view = {"fire": False}

    class Cam(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.end_headers()
            try:
                self.wfile.write(hillside(view["fire"]) if "heat" in self.path else open(f"{d}/river.ts", "rb").read())
            except OSError:
                pass

        def log_message(self, *a):
            pass

    web = http.server.ThreadingHTTPServer(("127.0.0.1", 18090), Cam)
    threading.Thread(target=web.serve_forever, daemon=True).start()
    river(d, 0.8)
    gauge = "a840410000000011"
    json.dump([
        {"id": "ridge", "name": "Κορυφή", "source": "http://user:secret@127.0.0.1:18090/heat.pgm", "at": [39.05, 22.95], "every_s": 5,
         "aim": {"facing": 200, "view": 40, "tilt": -3}, "look_for": {"kind": "heat", "scale": [-273.15, 382.2]}},
        {"id": "bridge", "name": "Κάμερα γέφυρας", "source": "http://127.0.0.1:18090/river.ts", "at": [39.049, 22.962], "every_s": 5,
         "look_for": {"kind": "water", "sensor": gauge, "field": "level", "marks": [[0.5, 0.9, 0], [0.5, 0.1, 4]]}},
    ], open(f"{d}/cameras.json", "w"))
    json.dump([{"id": gauge, "name": "Γέφυρα", "hazard": "flood", "at": [39.049, 22.962],
                "rules": [{"field": "level", "unit": "m", "test": "above", "watch": 2, "warning": 3}]}], open(f"{d}/sensors.json", "w"))

    def unit(n, name, *more):
        return start("serve", "--keys", keys, "--key", f"{keys}/unit-{n}.key", "--data", f"{d}/unit-{n}", "--name", name,
                     "--at", "39.05,22.95", "--public", f"127.0.0.1:181{n}0", "--ops", f"127.0.0.1:181{n}1", "--sensors", f"127.0.0.1:181{n}2",
                     "--battery-path", d, *more)

    snap = lambda n: ask(f"http://127.0.0.1:181{n}1/api/snapshot") or {}
    desk = lambda: (ask("https://127.0.0.1:18444/api/snapshot") or {}).get("reports", [])
    sound = lambda who: ["--vhf", f"sound={who}", "--vhf-call", f"UNIT-{ord(who) - 96}", "--vhf-ptt", f"program={d}/bin/ptt-{who}"]
    try:
        start("centre", "--keys", keys, "--data", f"{d}/centre", *tls, "--intake", "127.0.0.1:18443", "--desk", "127.0.0.1:18444")
        one = unit(1, "One", *sound("a"), "--cameras", f"{d}/cameras.json", "--sensor-list", f"{d}/sensors.json")
        unit(2, "Two", *sound("b"), "--centre", "https://localhost:18443", "--centre-cert", f"{keys}/tls.crt",
             "--link", "satellite_broadband=lo")
        wait("both units are up", lambda: snap(1) and snap(2))
        wait("unit two reaches 112", lambda: any(l["link"] == "satellite_broadband" and l["up"] for l in snap(2)["links"]))

        print("-- by radio")
        sos = {"id": "ab" * 16, "need": "trapped", "at": int(time.time()), "people": 2, "text": "Στην ταράτσα"}
        ask("http://127.0.0.1:18110/api/sos", sos, auth=False)
        wait("an SOS filed at unit one reaches 112 through unit two's radio", lambda: any(r["text"] == "Στην ταράτσα" for r in desk()))
        wait("its receipt comes back by radio", lambda: ask(f"http://127.0.0.1:18110/api/sos/{'ab' * 16}", auth=False)["state"] == "delivered")
        ask(f"https://127.0.0.1:18444/api/reports/{'ab' * 16}/answer", {"note": "Ερχόμαστε"})
        wait("so does the answer", lambda: ask(f"http://127.0.0.1:18110/api/sos/{'ab' * 16}", auth=False)["note"] == "Ερχόμαστε")
        order = run("sign", "--key", f"{keys}/national.key", "--at", "39.05,22.95", "--hazard", "wildfire").strip()
        ask("http://127.0.0.1:18121/api/orders", {"hex": order})
        wait("an alert entered at unit two goes on air at unit one", lambda: snap(1)["on_air"])

        print("-- by camera")
        cams = lambda: {c["id"]: c for c in snap(1)["sensors"]["cameras"]}
        wait("both cameras answer", lambda: all(c["heard"] for c in cams().values()))
        level = lambda: snap(1)["sensors"]["list"][0]["values"]["level"]["value"]
        assert abs(level() - 0.8) < 0.1, level()
        print(f"ok   the bridge camera reads {level():.2f} m; the film shows 0.80 m")
        assert snap(1)["sensors"]["detections"] == [], "nothing burns yet"
        view["fire"] = True
        river(d, 3.4)
        seen = lambda h: next((x for x in snap(1)["sensors"]["detections"] if x["hazard"] == h), None)
        f = wait("the thermal camera reports a fire", lambda: seen("wildfire"))
        # The fire is at 242.5 of 320 pixels: 10.6 degrees right of the middle.
        assert abs(f["views"][0]["bearing"] - 210.6) < 0.5 and not f["confirmed"] and "sighting" in f, f
        wait("the high water is reported", lambda: seen("flood"))

        def picture():
            try:
                return ask(f"http://127.0.0.1:18111/api/fires/{f['id']}/picture", raw=True)
            except AssertionError:
                return None  # it takes a moment to make
        pic = wait("the operator gets the picture", picture, 10)
        assert pic[:2] == b"\xff\xd8", pic[:20]
        if os.environ.get("KEEP"):
            open(os.environ["KEEP"], "wb").write(pic)
        wait("112 has both reports, by radio", lambda: {"Φωτιά 211°: Κορυφή", "Πλημμύρα: Γέφυρα"} <= {r["text"] for r in desk()}, 180)
        web.shutdown(), web.server_close()
        fault = wait("a camera that fails is shown", lambda: cams()["ridge"]["fault"])
        assert "secret" not in fault, fault

        if shutil.which("direwolf"):
            print("-- through Direwolf")
            open(f"{d}/asoundrc", "w").write(f'pcm.tape {{ type file slave.pcm null file "{d}/tape" format raw }}\n')
            open(f"{d}/dw.conf", "w").write("ADEVICE stdin tape\nARATE 48000\nCHANNEL 0\nMYCALL UNIT-3\nMODEM 1200\nFX25TX 32\nAGWPORT 0\nKISSPORT 18101\nDWAIT 0\n")
            ear = subprocess.Popen([f"{d}/bin/arecord", "-D", "c"], stdout=subprocess.PIPE)
            started.append(ear)
            log = open(f"{d}/dw.log", "w")
            dw = subprocess.Popen(["direwolf", "-c", f"{d}/dw.conf", "-t", "0"], stdin=ear.stdout, stdout=log, stderr=log,
                                  env=dict(env, ALSA_CONFIG_PATH=f"/usr/share/alsa/alsa.conf:{d}/asoundrc"))
            started.append(dw)
            unit(3, "Three", "--vhf", "kiss=127.0.0.1:18101", "--vhf-call", "UNIT-3")
            wait("unit three hears the repeated alert through Direwolf", lambda: snap(3).get("on_air"), 150)
            ask("http://127.0.0.1:18130/api/sos", dict(sos, id="cd" * 16, text="Από τρία"), auth=False)

            def tape():
                # The null device has no clock, so play what Direwolf sends by hand.
                at = 0
                while True:
                    time.sleep(1)
                    raw = open(f"{d}/tape", "rb").read()[at:] if os.path.exists(f"{d}/tape") else b""
                    if len(raw) < 9600 or ether.pressed("a") or ether.pressed("b"):
                        continue
                    time.sleep(1)
                    raw = open(f"{d}/tape", "rb").read()[at:]
                    at += len(raw)
                    open(f"{d}/ptt-c", "w").write("on")
                    subprocess.run([f"{d}/bin/aplay", "-D", "c"], input=raw, timeout=300)
                    open(f"{d}/ptt-c", "w").write("off")
            threading.Thread(target=tape, daemon=True).start()
            wait("its SOS reaches 112 through Direwolf and unit two", lambda: any(r["text"] == "Από τρία" for r in desk()), 240)
        else:
            print("--   Direwolf is not installed, so that part is left out")

        assert ether.silent == 0, f"{ether.silent} pieces of sound were sent with the button released"
        # Stop a unit in the middle of a transmission: the button must come up.
        for i in range(20):
            order = run("sign", "--key", f"{keys}/national.key", "--at", "39.05,22.95", "--hazard", "flood").strip()
            ask("http://127.0.0.1:18111/api/orders", {"hex": order})
        wait("unit one transmits", lambda: ether.pressed("a"), 60)
        one.terminate()
        one.wait(10)
        assert not ether.pressed("a"), "the transmitter stayed on"
        print("ok   a unit that is stopped while it transmits releases the button")
    except BaseException:
        if os.path.exists(f"{d}/dw.log"):
            print(open(f"{d}/dw.log", errors="replace").read()[-3000:])
        for n in (1, 2, 3):
            try:
                print(n, json.dumps({k: snap(n).get(k) for k in ("links", "sensors", "vhf", "queued")}, ensure_ascii=False)[:1500])
            except Exception as e:
                print(n, e)
        raise
    finally:
        for p in started:
            p.terminate()
        for p in started:
            p.wait(10)
        shutil.rmtree(d, ignore_errors=True)
    print("PASSED")


if __name__ == "__main__":
    main()
