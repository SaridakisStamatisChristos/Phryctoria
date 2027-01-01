#!/usr/bin/env python3
"""Proves that reports really leave through the chosen link and move to the next.

Builds two network namespaces joined by two virtual cables, one standing for the
5G modem and one for the Starlink terminal, and runs the real unit and 112 centre
in them. Byte counters on each cable show which one brought the receipts back. Sent bytes
would not do, because a dead link still swallows retries.

Needs Linux, root, Python 3.12 and pyroute2:

    cargo build --release && sudo python3 tests/failover.py target/release/phryktoria
"""
import http.client, json, os, subprocess, sys, tempfile, time, urllib.request
from pathlib import Path
from pyroute2 import IPRoute

BIN = Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/phryktoria").resolve()
FILTER = os.environ.get("RP_FILTER", "2")  # 1 shows the fault that the unit warns about
CENTRE = "10.77.9.1"
LINKS = {"cellular": ("wwan0", "10.77.1", 100), "satellite_broadband": ("star0", "10.77.2", 200)}


def new_net():
    os.unshare(os.CLONE_NEWNET)
    with IPRoute() as ip:
        ip.link("set", index=1, state="up")
    return os.open("/proc/self/ns/net", os.O_RDONLY)


centre_ns, unit_ns = new_net(), new_net()


def within(ns):
    os.setns(ns, os.CLONE_NEWNET)


def device(ip, name):
    return ip.link_lookup(ifname=name)[0]


def build():
    within(unit_ns)
    with IPRoute() as ip:
        for name, net, _ in LINKS.values():
            ip.link("add", ifname=name, kind="veth", peer={"ifname": "far-" + name, "net_ns_fd": centre_ns})
            i = device(ip, name)
            ip.addr("add", index=i, address=net + ".2", prefixlen=24)
            ip.link("set", index=i, state="up")
            Path(f"/proc/sys/net/ipv4/conf/{name}/rp_filter").write_text(FILTER)
    within(centre_ns)
    with IPRoute() as ip:
        ip.addr("add", index=1, address=CENTRE, prefixlen=32)
        for name, net, _ in LINKS.values():
            i = device(ip, "far-" + name)
            ip.addr("add", index=i, address=net + ".1", prefixlen=24)
            ip.link("set", index=i, state="up")
    within(unit_ns)
    with IPRoute() as ip:
        for name, net, metric in LINKS.values():
            ip.route("add", dst=CENTRE + "/32", gateway=net + ".1", oif=device(ip, name), priority=metric)


def silence(link, on):
    """Lose every reply while the cable still looks healthy, as a blocked dish does."""
    name, net, _ = LINKS[link]
    within(centre_ns)
    with IPRoute() as ip:
        ip.addr("del" if on else "add", index=device(ip, "far-" + name), address=net + ".1", prefixlen=24)
    within(unit_ns)


def unplug(link, on):
    name, net, metric = LINKS[link]
    with IPRoute() as ip:
        i = device(ip, name)
        ip.link("set", index=i, state="down" if on else "up")
        if not on:
            ip.route("replace", dst=CENTRE + "/32", gateway=net + ".1", oif=i, priority=metric)


def received(link):
    return int(next(l for l in Path("/proc/thread-self/net/dev").read_text().splitlines()
                    if l.strip().startswith(LINKS[link][0] + ":")).split(":")[1].split()[0])


def call(path, body=None, port=8081):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", json.dumps(body).encode() if body else None,
                                 {"authorization": f"Bearer {token}", "content-type": "application/json"})
    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req, timeout=5) as r:
        return json.loads(r.read() or b"null")


def sos(n, text):
    """File a report from an address of its own, as each phone on the Wi-Fi has."""
    id = f"{n:032x}"
    c = http.client.HTTPConnection("127.0.0.1", 8080, timeout=5, source_address=(f"127.1.0.{n}", 0))
    c.request("POST", "/api/sos", json.dumps({"id": id, "need": "medical", "people": 1, "text": text}),
              {"content-type": "application/json"})
    if (status := c.getresponse().status) not in (200, 201):
        sys.exit(f"FAILED: report {n} was answered with {status}")
    return id


def links():
    return {l["link"]: l for l in call("/api/snapshot")["links"]}


def wait(what, ok, limit=40):
    start = time.monotonic()
    while time.monotonic() - start < limit:
        try:
            if ok():
                return time.monotonic() - start
        except OSError:
            pass
        time.sleep(0.05)
    sys.exit(f"FAILED: {what}")


count = 0


def report(n=20):
    """File reports of about 1 kB each and return how long until 112 confirmed all."""
    global count
    ids = []
    for _ in range(n):
        count += 1
        ids.append(sos(count, "x" * 400))
    return wait("delivery", lambda: all(call("/api/sos/" + i, port=8080)["delivered"] for i in ids))


def carried(expect, step, during):
    before = {l: received(l) for l in LINKS}
    seconds = during()
    used = {l: received(l) - before[l] for l in LINKS}
    other = next(l for l in LINKS if l != expect)
    print(f"{step}: 20 reports confirmed in {seconds:.1f} s; received " + ", ".join(f"{l} {b} B" for l, b in used.items()))
    if used[expect] < 20 * 100 or used[other] > used[expect] / 2:
        sys.exit(f"FAILED: expected {expect} to carry the reports")


build()
work = tempfile.TemporaryDirectory()
quiet = {"cwd": work.name, "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
out = subprocess.run([BIN, "init", "keys", "--demo"], cwd=work.name, check=True, capture_output=True, text=True).stdout
token = next(l.split("shown once: ")[1].strip() for l in out.splitlines() if "shown once: " in l)
within(centre_ns)
tls = ["--tls-cert", "keys/tls.crt", "--tls-key", "keys/tls.key"]
centre = subprocess.Popen([BIN, "centre", "--keys", "keys", "--data", "c", "--intake", "0.0.0.0:8443", *tls], **quiet)
within(unit_ns)
unit = subprocess.Popen(
    [BIN, "serve", "--keys", "keys", "--key", "keys/unit-1.key", "--data", "u", "--centre", "https://localhost:8443",
     "--centre-addr", f"{CENTRE}:8443", "--centre-cert", "keys/tls.crt",
     *[a for l, (name, _, _) in LINKS.items() for a in ("--link", f"{l}={name}")]], **quiet)
try:
    wait("both links up", lambda: all(links()[l]["up"] and links()[l]["rtt_ms"] is not None for l in LINKS))
    carried("cellular", "Both links work", report)

    silence("cellular", True)
    carried("satellite_broadband", "5G goes silent", report)
    wait("5G marked down", lambda: not links()["cellular"]["up"])

    unplug("satellite_broadband", True)
    wait("isolated", lambda: call("/api/snapshot")["mode"] == "isolated")
    print("Both lost: the unit knows it is alone")
    count += 1
    held = sos(count, "held")

    unplug("satellite_broadband", False)
    s = wait("held report", lambda: call("/api/sos/" + held, port=8080)["delivered"], 60)
    print(f"Starlink returns: the held report was confirmed after {s:.1f} s")

    silence("cellular", False)
    wait("5G back", lambda: links()["cellular"]["up"], 60)
    carried("cellular", "5G returns", report)
    print("PASSED")
finally:
    unit.kill(), centre.kill()
    unit.wait(), centre.wait()
