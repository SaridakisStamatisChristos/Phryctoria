#!/usr/bin/env python3
"""A live drill: the real programs over real connections, on a faster clock.

Starts a 112 centre and a unit, sends the sensor readings of an invented
wildfire, waits for the forecast to reach 112, signs the alert with two
officers' keys and checks that it goes on air marked as an exercise.

    cargo build --release && python3 tests/drill_live.py
"""
import json, os, re, ssl, subprocess, sys, tempfile, time, urllib.error, urllib.request

BIN = os.path.abspath("target/release/phryktoria")
SPEED = 30


def main():
    with tempfile.TemporaryDirectory() as d:
        env = dict(os.environ, PHRYKTORIA_TRAINING=f"{int(time.time())},{SPEED}")
        run = lambda *a: subprocess.run([BIN, *a], env=env, check=True, capture_output=True, text=True).stdout
        token = re.search(r"once: (\w+)", run("init", f"{d}/keys", "--demo")).group(1)
        run("drill", "files", f"{d}/valley")
        keys, tls = f"{d}/keys", ["--tls-cert", f"{d}/keys/tls.crt", "--tls-key", f"{d}/keys/tls.key"]
        started = []

        def start(*a):
            p = subprocess.Popen([BIN, *a], env=env, stdout=subprocess.DEVNULL, stderr=sys.stderr)
            started.append(p)

        ctx = ssl.create_default_context(cafile=f"{keys}/tls.crt")

        def ask(url, body=None):
            r = urllib.request.Request(url, json.dumps(body).encode() if body else None,
                                       {"authorization": f"Bearer {token}", "content-type": "application/json"})
            try:
                with urllib.request.urlopen(r, context=ctx if url.startswith("https") else None, timeout=5) as f:
                    return json.load(f)
            except urllib.error.URLError as e:
                if isinstance(e, urllib.error.HTTPError):
                    raise AssertionError(e.read().decode())
                return None

        def wait(what, f, seconds=90):
            end = time.time() + seconds
            while time.time() < end:
                v = f()
                if v:
                    print("ok  ", what)
                    return v
                time.sleep(0.3)
            raise AssertionError(f"never happened: {what}")

        unit, desk = "http://127.0.0.1:18081/api/", "https://127.0.0.1:18444/api/"
        try:
            start("centre", "--keys", keys, "--data", f"{d}/centre", *tls,
                  "--intake", "127.0.0.1:18443", "--desk", "127.0.0.1:18444")
            start("serve", "--keys", keys, "--key", f"{keys}/unit-1.key", "--data", f"{d}/unit", "--at", "38.5523,24.9540",
                  "--public", "127.0.0.1:18080", "--ops", "127.0.0.1:18081",
                  "--centre", "https://localhost:18443", "--centre-cert", f"{keys}/tls.crt", "--link", "satellite_broadband=lo",
                  "--sensor-list", f"{d}/valley/sensors.json", "--sensors", "127.0.0.1:18082",
                  "--region", f"{d}/valley/region.json")
            wait("the unit is up and says it is a drill", lambda: (ask(unit + "snapshot") or {}).get("training"))
            wait("the unit reaches 112", lambda: any(l["up"] for l in ask(unit + "snapshot")["links"]))
            start("drill", "wildfire", "--to", "http://127.0.0.1:18082", "--from", "8")

            def forecast():
                for f in ask(unit + "snapshot")["forecast"]["list"]:
                    if any(r["chance"] >= 50 for r in f["risks"]):
                        return f
            f = wait("the forecast names a threatened place", forecast)
            wait("112 reads the forecast", lambda: any(r["text"].startswith("Πρόβλεψη: ") for r in ask(desk + "snapshot")["reports"]))
            s = ask(unit + "snapshot")
            assert s["on_air"] == [], "nothing goes on air by itself"
            at = f"{f['centre']['lat_e6'] / 1e6},{f['centre']['lon_e6'] / 1e6}"
            order = ["--hazard", "wildfire", "--at", at, "--radius", str(f["radius_m"]), "--code", "101"]
            one = run("sign", "--key", f"{keys}/officer-a.key", *order).strip()
            try:
                ask(unit + "orders", {"hex": one})
                raise SystemExit("one officer was enough")
            except AssertionError as e:
                assert "two different officers" in str(e), e
            print("ok   one officer is refused")
            both = run("sign", "--key", f"{keys}/officer-a.key", "--key", f"{keys}/officer-b.key", *order).strip()
            assert ask(unit + "orders", {"hex": both})["outcome"] == "new"
            air = wait("the alert is on air", lambda: ask(unit + "snapshot")["on_air"])
            assert air[0]["message_identifier"] == 4380 and air[0]["el"].startswith("ΑΣΚΗΣΗ"), air
            print("ok   marked as an exercise, in the test category")
        finally:
            for p in started:
                p.terminate()
            for p in started:
                p.wait(10)
    print("PASSED")


if __name__ == "__main__":
    main()
