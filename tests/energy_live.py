#!/usr/bin/env python3
"""The LoRa radios and the energy manager with the real program.

Three units talk over stand-ins for the radios, which speak the same words as
the firmware on the same kind of serial port, and share one channel: two RNodes,
or two RUI3 modules, as the kinds do not hear each other. Stand-ins for a Victron
battery monitor, a solar charger and a GX device feed the energy manager.

    cargo build --release && python3 tests/energy_live.py
"""
import json, os, pty, re, shutil, socket, struct, subprocess, sys, tempfile, threading, time, tty
import urllib.error, urllib.request, ssl

BIN = os.path.abspath("target/release/phryktoria")
END, ESC = 0xC0, 0xDB


class Port:
    """A serial port that the program opens by name."""

    def __init__(self, path):
        self.lock = threading.Lock()
        self.fd, self.slave = pty.openpty()
        tty.setraw(self.slave)
        os.symlink(os.ttyname(self.slave), path)
        self.path = path

    def write(self, b):
        with self.lock:
            if self.fd >= 0:
                os.write(self.fd, b)

    def unplug(self):
        # The system gives a closed number to the next socket, so forget it at once.
        with self.lock:
            fd, self.fd = self.fd, -1
        os.unlink(self.path)
        os.close(self.slave)
        os.close(fd)


class Air:
    def __init__(self):
        self.radios, self.sent, self.cut = [], 0, False

    def send(self, who, frame):
        self.sent += 1
        if not self.cut:
            for r in self.radios:
                if r is not who and type(r) is type(who) and r.channel() == who.channel():
                    r.hear(frame)


class Rnode(threading.Thread):
    def __init__(self, path, air):
        super().__init__(daemon=True)
        self.port, self.air, self.set, self.on, self.stopped = Port(path), air, {}, False, False
        air.radios.append(self)
        self.start()

    def channel(self):
        return self.on and tuple(sorted((k, v) for k, v in self.set.items() if k != 3))

    def say(self, kind, body):
        out = bytearray([END, kind])
        for b in body:
            out += {END: b"\xDB\xDC", ESC: b"\xDB\xDD"}.get(b, bytes([b]))
        self.port.write(bytes(out + bytes([END])))

    def hear(self, frame):
        self.say(0x23, [120])  # signal strength comes first, as from the firmware
        self.say(0x24, [20])
        self.say(0x00, frame)

    def restart(self):
        self.set, self.on = {}, False
        self.say(0x55, [0xF8])

    def run(self):
        buf, esc = bytearray(), False
        while not self.stopped:
            try:
                data = os.read(self.port.fd, 1000)
            except OSError:
                return
            for b in data:
                if b == END:
                    if len(buf) > 1:
                        self.obey(buf[0], bytes(buf[1:]))
                    buf, esc = bytearray(), False
                elif b == ESC:
                    esc = True
                else:
                    buf.append({0xDC: END, 0xDD: ESC}[b] if esc else b)
                    esc = False

    def obey(self, kind, body):
        if kind == 0x08 and body == b"\x73":
            self.say(0x08, [0x46])
        elif kind in (1, 2, 3, 4, 5):
            self.set[kind] = body
            # The chip's steps round the frequency.
            self.say(kind, struct.pack(">I", struct.unpack(">I", body)[0] - 11) if kind == 1 else body)
        elif kind == 0x06:
            if body != b"\xFF":
                self.on = body == b"\x01" and len(self.set) == 5
            self.say(0x06, [int(self.on)])
        elif kind == 0x00 and self.on:
            threading.Timer(0.05, self.air.send, (self, body)).start()


class Rui3(threading.Thread):
    def __init__(self, path, air):
        super().__init__(daemon=True)
        self.port, self.air, self.p2p, self.rx, self.mode = Port(path), air, None, False, 1
        air.radios.append(self)
        self.start()

    def channel(self):
        return self.p2p and self.p2p.rsplit(":", 1)[0]

    def line(self, *t):
        self.port.write("".join(x + "\r\n" for x in t).encode())

    def hear(self, frame):
        if self.rx:
            self.line(f"+EVT:RXP2P:-71:9:{frame.hex().upper()}")

    def run(self):
        buf = b""
        while True:
            try:
                buf += os.read(self.port.fd, 1000)
            except OSError:
                return
            while b"\r\n" in buf:
                l, buf = buf.split(b"\r\n", 1)
                self.obey(l.decode())

    def obey(self, l):
        if l == "AT":
            self.line("", "OK")
        elif l == "AT+NWM=0":
            if self.mode == 0:
                return self.line("OK")
            self.mode = 0
            self.line("RAKwireless RAK3172", "Version: RUI_4.0.6_RAK3172-E", "Current Work Mode: LoRa P2P.")
        elif self.mode:
            self.line("AT_ERROR")
        elif l.startswith("AT+PRECV="):
            on = l != "AT+PRECV=0"
            if on and self.rx:
                return self.line("AT_BUSY_ERROR")
            self.rx = on
            self.line("OK")
        elif l.startswith("AT+P2P=") or l.startswith("AT+PSEND="):
            if self.rx:
                return self.line("AT_BUSY_ERROR")
            what = l.split("=")[1]
            if "P2P" in l:
                self.p2p = what
                return self.line("OK")
            if len(what) > 510 or not re.fullmatch("([0-9A-Fa-f]{2})+", what):
                return self.line("AT_PARAM_ERROR")
            self.line("OK")
            time.sleep(0.05)
            self.air.send(self, bytes.fromhex(what))
            self.line("+EVT:TXP2P DONE")
        elif l:
            self.line("AT_ERROR")


class Victron(threading.Thread):
    """A battery monitor, or a solar charger, on VE.Direct."""

    def __init__(self, path, fields):
        super().__init__(daemon=True)
        self.port, self.fields, self.silent = Port(path), fields, False
        self.start()

    def run(self):
        while True:
            time.sleep(0.3)
            if not self.silent:
                b = b"".join(f"\r\n{k}\t{v}".encode() for k, v in self.fields().items()) + b"\r\nChecksum\t"
                self.port.write(b + bytes([-sum(b) % 256]))


def gx(port, state):
    """A GX device on Modbus/TCP."""
    s = socket.create_server(("127.0.0.1", port))

    def serve(c):
        while m := c.recv(12):
            at, n = struct.unpack(">HH", m[8:12])
            regs = {840: 262, 841: 0, 842: state["watts"] & 0xFFFF, 843: int(state["charge"]), 850: int(state["sun"])}
            body = b"".join(struct.pack(">H", regs[at + i]) for i in range(n))
            c.sendall(m[:4] + struct.pack(">HBBB", 3 + len(body), m[6], m[7], len(body)) + body)

    def accept():
        while True:
            threading.Thread(target=serve, args=(s.accept()[0],), daemon=True).start()
    threading.Thread(target=accept, daemon=True).start()


def main():
    d = tempfile.mkdtemp()
    run = lambda *a: subprocess.run([BIN, *a], check=True, capture_output=True, text=True).stdout
    keys = f"{d}/keys"
    token = re.search(r"once: (\w+)", run("init", keys, "--demo", "--units", "3")).group(1)
    ctx = ssl.create_default_context(cafile=f"{keys}/tls.crt")
    started, n_ports = {}, [0]

    def ask(url, body=None, auth=True):
        h = {"content-type": "application/json", **({"authorization": f"Bearer {token}"} if auth else {})}
        r = urllib.request.Request(url, json.dumps(body).encode() if body else None, h)
        try:
            with urllib.request.urlopen(r, context=ctx if url.startswith("https") else None, timeout=10) as f:
                return json.load(f)
        except urllib.error.HTTPError as e:
            raise AssertionError(f"{e.code} {e.read().decode()}")
        except urllib.error.URLError:
            return None

    def wait(what, f, seconds=60):
        t = time.time()
        while time.time() < t + seconds:
            if v := f():
                print(f"ok   {what} ({time.time() - t:.0f} s)", flush=True)
                return v
            time.sleep(0.2)
        raise AssertionError(f"never happened: {what}")

    def unit(n, *more):
        started[n] = subprocess.Popen([BIN, "serve", "--keys", keys, "--key", f"{keys}/unit-{n}.key", "--data", f"{d}/unit-{n}", "--name", f"U{n}",
                                       "--at", "39.05,22.95", "--public", f"127.0.0.1:182{n}0", "--ops", f"127.0.0.1:182{n}1", "--sensors", f"127.0.0.1:182{n}2",
                                       "--battery-path", d, *more], stdout=subprocess.DEVNULL)

    snap = lambda n: ask(f"http://127.0.0.1:182{n}1/api/snapshot") or {}
    desk = lambda: (ask("https://127.0.0.1:18544/api/snapshot") or {}).get("reports", [])
    mesh = lambda n: next((l for l in snap(n).get("links", []) if l["link"] == "mesh"), {})
    centre = ["--centre", "https://localhost:18543", "--centre-cert", f"{keys}/tls.crt", "--link", "satellite_broadband=lo"]
    try:
        bad = subprocess.run([BIN, "serve", "--keys", keys, "--key", f"{keys}/unit-1.key", "--data", f"{d}/x", "--lora", "rnode=/x", "--lora-mhz", "868.1", "--lora-dbm", "20"],
                             capture_output=True, text=True)
        assert bad.returncode and "at most 14 dBm" in bad.stderr, bad.stderr
        print("ok   more power than the open band allows is refused")
        started["centre"] = subprocess.Popen([BIN, "centre", "--keys", keys, "--data", f"{d}/centre", "--tls-cert", f"{keys}/tls.crt", "--tls-key", f"{keys}/tls.key",
                                              "--intake", "127.0.0.1:18543", "--desk", "127.0.0.1:18544"], stdout=subprocess.DEVNULL)
        for kind, radio in (("rnode", Rnode), ("rui3", Rui3)):
            print(f"-- {kind}")
            air = Air()
            one, two = (radio(f"{d}/{kind}-{i}", air) for i in (1, 2))
            unit(1, "--lora", f"{kind}={d}/{kind}-1")
            unit(2, "--lora", f"{kind}={d}/{kind}-2", *centre)
            wait("both radios work", lambda: mesh(1).get("up") and mesh(2).get("up"), 90)
            assert one.channel() == two.channel() and one.channel(), one.channel()
            wait("unit two reaches 112", lambda: any(l["link"] == "satellite_broadband" and l["up"] for l in snap(2)["links"]))
            id_ = os.urandom(16).hex()
            sos = {"id": id_, "need": "trapped", "at": int(time.time()), "people": 2, "text": f"Με {kind}"}
            ask("http://127.0.0.1:18210/api/sos", sos, auth=False)
            wait("an SOS reaches 112 through the radio", lambda: any(r["text"] == f"Με {kind}" for r in desk()))
            wait("its receipt comes back", lambda: ask(f"http://127.0.0.1:18210/api/sos/{id_}", auth=False)["state"] == "delivered")
            order = run("sign", "--key", f"{keys}/national.key", "--at", "39.05,22.95", "--hazard", "radiation", "--code", "106").strip()
            ask("http://127.0.0.1:18221/api/orders", {"hex": order})
            wait("a radiation alert goes on air at the other unit", lambda: any(a for a in snap(1)["on_air"]))
            # An operator silences the transmitter.
            ask("http://127.0.0.1:18211/api/links", {"link": "mesh", "up": False})
            time.sleep(3)
            before = air.sent
            order = run("sign", "--key", f"{keys}/national.key", "--at", "39.05,22.95", "--hazard", "flood").strip()
            ask("http://127.0.0.1:18211/api/orders", {"hex": order})
            time.sleep(2)
            mine = mesh(1)["detail"]
            time.sleep(3)
            assert mesh(1)["detail"].split("↑")[1] == mine.split("↑")[1], "it sends though it is switched off"
            print("ok   a radio that is switched off stays silent")
            ask("http://127.0.0.1:18211/api/links", {"link": "mesh", "up": None})
            # The module starts anew, as after a dip in voltage.
            if kind == "rnode":
                one.restart()
            else:
                one.rx, one.p2p = False, None
                one.line("RAKwireless RAK3172", "Current Work Mode: LoRa P2P.")
            wait("a radio that restarts is set up again", lambda: one.channel() == two.channel() and one.channel() and mesh(1)["up"])
            id_ = os.urandom(16).hex()
            ask("http://127.0.0.1:18210/api/sos", dict(sos, id=id_, text=f"Πάλι {kind}"), auth=False)
            wait("and reports flow again", lambda: any(r["text"] == f"Πάλι {kind}" for r in desk()), 90)
            one.port.unplug()
            wait("a radio that is unplugged is shown", lambda: not mesh(1)["up"] and "LoRa" in (mesh(1)["detail"] or ""))
            air.radios.remove(one)
            one = radio(f"{d}/{kind}-1", air)
            wait("and works again once it is back", lambda: mesh(1)["up"], 60)
            for n in (1, 2):
                started.pop(n).terminate()
            time.sleep(1.5)

        print("-- energy")
        s = {"charge": 62.0, "watts": -200, "sun": 0}
        for p in ("starlink", "cameras", "generator"):
            open(f"{d}/{p}", "w").write(f"#!/bin/sh\necho $1 > {d}/{p}.is\n")
            os.chmod(f"{d}/{p}", 0o755)
        is_ = lambda p: open(f"{d}/{p}.is").read().strip() if os.path.exists(f"{d}/{p}.is") else None
        shunt = Victron(f"{d}/shunt", lambda: {"PID": "0xA389", "V": 26200, "I": s["watts"] * 1000 // 26, "P": s["watts"], "SOC": int(s["charge"] * 10)})
        Victron(f"{d}/mppt", lambda: {"PID": "0xA053", "V": 26200, "I": 0, "VPV": 50000, "PPV": s["sun"]})
        plan = {"battery_wh": 2500, "meters": [f"vedirect={d}/shunt", f"vedirect={d}/mppt"], "loads": [
            {"name": "Υπολογιστής", "watts": 40},
            {"name": "Starlink", "watts": 75, "off_below": 30, "switch": f"{d}/starlink", "link": "satellite_broadband"},
            {"name": "Κάμερες", "watts": 25, "off_below": 40, "switch": f"{d}/cameras"}],
            "generator": {"switch": f"{d}/generator", "automatic": True}}
        json.dump(plan, open(f"{d}/power.json", "w"))
        unit(1, "--power", f"{d}/power.json", *centre)
        power = lambda: snap(1).get("power") or {}
        wait("the meters are read", lambda: power().get("charge") == 62 and power().get("solar_w") == 0)
        assert abs(power()["hours"] - 6.5) < 0.1, power()  # 52% of 2500 Wh at 200 W
        assert snap(1)["battery"] == 62 or wait("the unit knows its charge", lambda: snap(1)["battery"] == 62)
        wait("every switch is set at the start", lambda: (is_("starlink"), is_("cameras"), is_("generator")) == ("on", "on", "off"))
        wait("unit one reaches 112", lambda: any(l["link"] == "satellite_broadband" and l["up"] for l in snap(1)["links"]))
        s["charge"] = 24.0
        wait("the cameras go off first", lambda: is_("cameras") == "off")
        time.sleep(3)
        assert is_("starlink") == "on", "the only way to 112 must stay"
        print("ok   Starlink stays on, as it is the only way to 112")
        wait("the generator starts after a minute of low charge", lambda: is_("generator") == "on", 90)
        s.update(charge=81.0, watts=900)
        wait("and stops when the battery is full", lambda: is_("generator") == "off")
        ask("http://127.0.0.1:18211/api/power", {"part": "Starlink", "choice": "off"})
        wait("an operator can switch a part off", lambda: is_("starlink") == "off")
        ask("http://127.0.0.1:18211/api/power", {"part": "Starlink", "choice": "auto"})
        ask("http://127.0.0.1:18211/api/power", {"part": None, "choice": "on"})
        wait("and start the generator", lambda: is_("generator") == "on")
        os.remove(f"{d}/generator")
        ask("http://127.0.0.1:18211/api/power", {"part": None, "choice": "off"})
        wait("a switch that fails is shown", lambda: power()["generator"]["state"]["fault"])
        shunt.port.unplug()
        wait("a meter that falls silent is shown", lambda: power()["charge"] is None, 150)
        audit = json.dumps(ask("http://127.0.0.1:18211/api/audit"))
        assert "set Starlink to off" in audit and "set the generator to on" in audit
        started.pop(1).terminate()
        time.sleep(1)
        s.update(charge=55.0, watts=-118, sun=131)
        gx(18602, s)
        plan["meters"] = ["gx=127.0.0.1:18602"]
        json.dump(plan, open(f"{d}/power.json", "w"))
        unit(1, "--power", f"{d}/power.json")
        v = wait("a GX device is read", lambda: power() if power().get("charge") == 55 else None)
        assert (v["battery_w"], v["solar_w"], v["use_w"]) == (-118, 131, 249), v
    except BaseException:
        for n in (1, 2):
            try:
                print(n, json.dumps({k: snap(n).get(k) for k in ("links", "power", "queued")}, ensure_ascii=False)[:1800])
            except Exception as e:
                print(n, e)
        raise
    finally:
        for p in started.values():
            p.terminate()
        for p in started.values():
            p.wait(10)
        shutil.rmtree(d, ignore_errors=True)
    print("PASSED")


if __name__ == "__main__":
    main()
