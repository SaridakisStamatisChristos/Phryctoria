// Simulation model: terrain, radio, hazards, people and message flow. No drawing here.
"use strict";
const SIM = (() => {
  const NX = 240, NY = 160, KM = 0.1; // 24 x 16 km in 100 m cells
  const at = (x, y) => Math.min(NY - 1, Math.max(0, y / KM | 0)) * NX + Math.min(NX - 1, Math.max(0, x / KM | 0));
  const rng = seed => () => { seed = seed + 0x6D2B79F5 | 0; let t = Math.imul(seed ^ seed >>> 15, 1 | seed); t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t; return ((t ^ t >>> 14) >>> 0) / 4294967296; };

  // ---- terrain: an imaginary region, so no real place is misdrawn ----
  const hash = (i, j) => { const s = Math.sin(i * 127.1 + j * 311.7) * 43758.5453; return s - Math.floor(s); };
  const smooth = t => t * t * (3 - 2 * t);
  const noise = (x, y) => { const i = Math.floor(x), j = Math.floor(y), u = smooth(x - i), v = smooth(y - j); return (hash(i, j) * (1 - u) + hash(i + 1, j) * u) * (1 - v) + (hash(i, j + 1) * (1 - u) + hash(i + 1, j + 1) * u) * v; };
  const fbm = (x, y) => noise(x, y) * .5 + noise(x * 2.1, y * 2.1) * .27 + noise(x * 4.3, y * 4.3) * .15 + noise(x * 8.9, y * 8.9) * .08;
  const coast = y => 18.6 + 1.3 * Math.sin(y * .62 + .4) + .5 * Math.sin(y * 1.9) + .5 * (fbm(3, y * 1.3) - .5);
  const river = x => 8 + .9 * Math.sin(x * .55) + .25 * Math.sin(x * 1.7);
  const peaks = [[6.5, 4.4, 760, 2.7], [8.8, 12, 620, 2.5], [2.2, 9.5, 820, 3.1], [13.6, 2.6, 330, 1.5], [15.2, 11.2, 260, 1.1], [11.6, 6, 240, 1.2]];
  const H = new Float32Array(NX * NY), HAND = new Float32Array(NX * NY).fill(999);
  for (let j = 0; j < NY; j++) for (let i = 0; i < NX; i++) {
    const x = (i + .5) * KM, y = (j + .5) * KM, d = coast(y) - x;
    let h = 0;
    if (d > 0) {
      const edge = Math.min(1, d / 1.4);
      for (const [px, py, a, s] of peaks) h += a * Math.exp(-((x - px) ** 2 + (y - py) ** 2) / (2 * s * s));
      h = (h * (.72 + .56 * fbm(x * .9, y * .9)) + 60 * fbm(x * 1.7 + 9, y * 1.7) + 7 * Math.min(d, 9)) * edge + 2;
      const v = Math.abs(y - river(x)), cut = Math.exp(-((v / .75) ** 2)) * Math.min(1, Math.max(0, (x - 3) / 3));
      h = h * (1 - .86 * cut) + 2;
      if (x > 4) HAND[j * NX + i] = v * 14 + Math.max(0, h - (7 * Math.min(d, 9) * .3 + 4)) * .12;
    }
    const isle = 165 * Math.exp(-(((x - 22) / .75) ** 2 + ((y - 4.6) / 1.05) ** 2)) * (.8 + .5 * fbm(x * 3, y * 3)) - 22;
    H[j * NX + i] = d > 0 ? h : Math.max(0, isle);
  }
  const land = c => H[c] > 0;

  // ---- radio ----
  // Hata at 800 MHz with a rural correction, plus one ITU-R P.526 knife edge for
  // the worst obstacle. Links are limited by the phone's 23 dBm uplink.
  const LTE = { mhz: 800, budget: 135, rural: 19 }, LORA = { mhz: 868, budget: 142 };
  function diffraction(x0, y0, h0, x1, y1, h1, mhz) {
    const d = Math.hypot(x1 - x0, y1 - y0), n = Math.min(80, d / .12 | 0), wave = 300 / mhz;
    let worst = -9;
    for (let k = 1; k < n; k++) {
      const t = k / n, a = d * t * 1000, b = d * (1 - t) * 1000;
      const over = H[at(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t)] - (h0 + (h1 - h0) * t);
      worst = Math.max(worst, over * Math.sqrt(2 * (a + b) / (wave * a * b)));
    }
    return worst < -.78 ? 0 : 6.9 + 20 * Math.log10(Math.sqrt((worst - .1) ** 2 + 1) + worst - .1);
  }
  function lteLoss(s, x, y) {
    const d = Math.max(.05, Math.hypot(x - s.x, y - s.y)), hb = s.mast, f = Math.log10(LTE.mhz);
    const hata = 69.55 + 26.16 * f - 13.82 * Math.log10(hb) + (44.9 - 6.55 * Math.log10(hb)) * Math.log10(d) - LTE.rural;
    return hata + diffraction(s.x, s.y, H[at(s.x, s.y)] + hb, x, y, H[at(x, y)] + 1.5, LTE.mhz);
  }
  const REACH = 12;
  const hears = (s, x, y) => Math.hypot(x - s.x, y - s.y) < REACH && lteLoss(s, x, y) <= LTE.budget + s.gain;
  function cover(s) {
    const g = new Uint8Array(NX * NY);
    for (let j = 0; j < NY; j++) for (let i = 0; i < NX; i++) {
      const x = (i + .5) * KM, y = (j + .5) * KM;
      if (hears(s, x, y)) g[j * NX + i] = 1;
    }
    return g;
  }
  function meshLink(a, b) {
    const d = Math.hypot(a.x - b.x, a.y - b.y);
    if (d > 20) return false;
    const free = 32.45 + 20 * Math.log10(Math.max(.05, d)) + 20 * Math.log10(LORA.mhz);
    return free + diffraction(a.x, a.y, H[at(a.x, a.y)] + a.mast, b.x, b.y, H[at(b.x, b.y)] + b.mast, LORA.mhz) <= LORA.budget;
  }

  const VILLAGES = [["Λιμάνι", "Limani", 18, 8.6, 150], ["Άνω Χώρα", "Ano Chora", 9.4, 7.5, 70], ["Πεύκα", "Pefka", 14.3, 4.9, 85], ["Αμμουδιά", "Ammoudia", 18.2, 3.4, 85],
    ["Μύλος", "Mylos", 13.6, 9.3, 75], ["Κάστρο", "Kastro", 12.4, 13.2, 60], ["Όρμος", "Ormos", 16.6, 13.6, 80], ["Νησί", "Nisi", 22, 4.9, 45]].map(([el, en, x, y, n]) => ({ el, en, x, y, n }));
  const TOWERS = [[17.2, 7.6], [10.6, 6.6], [16.2, 4.1], [14.6, 10.6], [13.2, 13.9], [22, 4.6], [17, 12.6]];
  const SAFE = [[18.9, 8.9], [18.8, 2.9], [16.9, 14.4]];
  const TYPES = { case: { mast: 9, gain: 0, watts: 260, wh: 2250, setup: 15, max: 4 }, pack: { mast: 3, gain: -4, watts: 85, wh: 900, setup: 6, max: 4 }, relay: { mast: 3, watts: .5, wh: 90, setup: 2, max: 6 } };

  function create(scenario) {
    const R = rng(2027), S = { scenario, t: 0, people: [], towers: [], units: [], fire: null, water: 0, quake: null, alert: null, packets: [], log: [], hist: [], sos: { made: 0, at112: 0 }, dirty: true, nextId: 1 };
    const g = () => (R() + R() + R() - 1.5) / 1.5;
    for (const v of VILLAGES) for (let k = 0; k < v.n; k++) {
      let x, y, tries = 0;
      do { x = v.x + g() * (v.n / 95 + .35); y = v.y + g() * (v.n / 95 + .35); } while (!land(at(x, y)) && ++tries < 60);
      if (land(at(x, y))) S.people.push({ x, y, warned: 0, base: 0, sos: 0, tower: false, unit: null });
    }
    // sos: 0 none, 1 no signal to send, 2 on a unit, 3 at 112
    S.towers = TOWERS.map(([x, y], i) => { const t = { id: "T" + i, x, y, mast: 30, gain: 3, up: true, dies: null }; t.cov = cover(t); return t; });
    for (const p of S.people) p.hear = S.towers.map(t => hears(t, p.x, p.y));
    if (scenario === "fire") { S.fire = { age: new Int16Array(NX * NY).fill(-1), front: [] }; ignite(S, 9.2, 5.3); ignite(S, 9.4, 5.6); [34, 14, null, 26, 48, null, 40].forEach((d, i) => S.towers[i].dies = d); }
    if (scenario === "quake") { S.quake = { x: 13.4, y: 7.6, at: 2 }; [2, 2, 2, 2, 46, null, 31].forEach((d, i) => S.towers[i].dies = d); }
    if (scenario === "flood") [30, null, 52, 22, 44, null, 36].forEach((d, i) => S.towers[i].dies = d);
    S.R = R;
    return S;
  }
  function say(S, k, o) { S.log.unshift({ t: S.t, k, ...o }); S.log.length = Math.min(S.log.length, 40); }
  function ignite(S, x, y) { const c = at(x, y); if (land(c) && S.fire.age[c] < 0) { S.fire.age[c] = 0; S.fire.front.push(c); } }
  const wet = (S, c) => S.water > 0 && HAND[c] < S.water;
  function danger(S, p, r) {
    if (S.fire) { const n = Math.ceil(r / KM), i0 = p.x / KM | 0, j0 = p.y / KM | 0; for (let j = Math.max(0, j0 - n); j <= Math.min(NY - 1, j0 + n); j += 2) for (let i = Math.max(0, i0 - n); i <= Math.min(NX - 1, i0 + n); i += 2) { const a = S.fire.age[j * NX + i]; if (a >= 0 && a < 40) return true; } return false; }
    if (S.quake) return S.t >= S.quake.at && Math.hypot(p.x - S.quake.x, p.y - S.quake.y) < r * 3.2 + 1.5;
    return S.water > 0 && HAND[at(p.x, p.y)] < S.water + r * 6;
  }

  const live = u => u.ready && u.wh > 0;
  // Route from each unit to 112: its own satellite, or hops over the mesh.
  function routes(S) {
    const L = S.units.filter(live), next = new Map();
    let edge = L.filter(u => u.sat && u.type !== "relay");
    edge.forEach(u => next.set(u, null));
    while (edge.length) {
      const more = [];
      for (const a of edge) for (const b of L) if (!next.has(b) && S.links.some(l => l.a === a && l.b === b || l.a === b && l.b === a)) { next.set(b, a); more.push(b); }
      edge = more;
    }
    return next;
  }
  function relink(S) {
    S.links = [];
    const L = S.units.filter(live);
    L.forEach((a, i) => L.slice(i + 1).forEach(b => { if (meshLink(a, b)) S.links.push({ a, b }); }));
    S.route = routes(S);
    for (const u of L) u.mode = u.type === "relay" || !u.lte ? "relay" : u.wh / TYPES[u.type].wh < .3 ? "low" : u.sat ? "connected" : S.route.has(u) ? "mesh" : "isolated";
    S.dirty = true;
  }
  function signal(S) {
    const L = S.units.filter(u => live(u) && u.lte && u.type !== "relay");
    for (const p of S.people) {
      p.tower = S.towers.some((t, i) => t.up && p.hear[i]);
      p.unit = p.tower ? null : L.find(u => hears(u, p.x, p.y)) || null;
    }
  }
  function place(S, type, x, y, quick) {
    const T = TYPES[type], u = { id: S.nextId++, type, x, y, mast: T.mast, gain: T.gain, wh: T.wh, sat: type !== "relay", lte: type !== "relay", ready: false, readyAt: S.t + (quick ? 0 : T.setup), held: 0 };
    S.units.push(u); say(S, "placed", { u }); if (quick) tickUnits(S, 0); return u;
  }
  function remove(S, u) { S.units = S.units.filter(v => v !== u); S.packets = S.packets.filter(k => k.from !== u); for (const p of S.people) if (p.sos === 2 && p.on === u) { p.sos = 1; p.on = null; p.moving = false; } relink(S); signal(S); }
  function tickUnits(S, dt) {
    let changed = false;
    for (const u of S.units) {
      if (!u.ready && S.t >= u.readyAt) { u.ready = true; if (u.type !== "relay") u.cov = cover(u); say(S, "ready", { u }); changed = true; }
      if (live(u)) {
        const was = u.wh / TYPES[u.type].wh, lowPower = was < .3 ? .45 : 1;
        u.wh = Math.max(0, u.wh - TYPES[u.type].watts * lowPower * dt / 60);
        const is = u.wh / TYPES[u.type].wh;
        if (was >= .3 && is < .3) { say(S, "low", { u }); changed = true; }
        if (u.wh === 0) { say(S, "dead", { u }); changed = true; }
      }
    }
    if (changed) { relink(S); signal(S); }
  }

  // Greedy placement: each unit goes where it reaches the most people who have
  // no signal now. Ties go to the place that can also join the mesh.
  function suggest(S, type, n) {
    const out = [], lost = new Set(S.people.filter(p => !S.towers.some((t, i) => t.up && p.hear[i]) && !S.units.some(u => u.type !== "relay" && u.lte && hears(u, p.x, p.y))));
    for (let k = 0; k < n && lost.size; k++) {
      let best = null;
      for (let j = 4; j < NY; j += 6) for (let i = 4; i < NX; i += 6) {
        const c = j * NX + i; if (!land(c) || wet(S, c) || S.fire && near(S, i * KM, j * KM)) continue;
        const s = { x: i * KM, y: j * KM, mast: TYPES[type].mast, gain: TYPES[type].gain }; let got = 0;
        for (const p of lost) if (hears(s, p.x, p.y)) got++;
        if (got && S.units.concat(out).some(u => meshLink(u, s))) got += .5;
        if (!best || got > best.got) best = { ...s, got };
      }
      if (!best || best.got < 3) break;
      out.push(best); for (const p of [...lost]) if (hears(best, p.x, p.y)) lost.delete(p);
    }
    return out;
  }
  const near = (S, x, y) => danger(S, { x, y }, 1);
  // A relay spot that joins the most cut-off units to one that reaches 112.
  function suggestRelay(S) {
    const L = S.units.filter(live), ok = L.filter(u => S.route.has(u)), cut = L.filter(u => !S.route.has(u));
    if (!ok.length || !cut.length) return null;
    let best = null;
    for (let j = 3; j < NY; j += 5) for (let i = 3; i < NX; i += 5) {
      const c = j * NX + i; if (!land(c) || S.fire && near(S, i * KM, j * KM)) continue;
      const s = { x: i * KM, y: j * KM, mast: 3 }; if (!ok.some(u => meshLink(u, s))) continue;
      const got = cut.filter(u => meshLink(u, s)).length; if (got && (!best || got > best.got)) best = { ...s, got };
    }
    return best;
  }

  function step(S) { // one minute
    S.t++;
    for (const t of S.towers) if (t.up && (t.dies === S.t || S.fire && S.fire.age[at(t.x, t.y)] >= 0 || wet(S, at(t.x, t.y)))) { t.up = false; say(S, "tower"); S.dirty = true; }
    if (S.fire) {
      const keep = [];
      for (const c of S.fire.front) {
        const a = ++S.fire.age[c]; if (a > 40) continue; keep.push(c);
        const i = c % NX, j = c / NX | 0;
        for (let dj = -1; dj <= 1; dj++) for (let di = -1; di <= 1; di++) {
          if (!di && !dj) continue; const m = i + di, n = j + dj; if (m < 0 || n < 0 || m >= NX || n >= NY) continue;
          const q = n * NX + m; if (!land(q) || S.fire.age[q] >= 0) continue;
          const l = Math.hypot(di, dj), wind = Math.exp(1.15 * (di * .92 + dj * .38) / l), slope = Math.exp(Math.max(-1, Math.min(1, (H[q] - H[c]) / 60)));
          if (S.R() < .026 * wind * slope / l) { S.fire.age[q] = 0; keep.push(q); }
        }
      }
      S.fire.front = keep;
    }
    if (S.scenario === "flood" && S.t > 8) S.water = Math.min(7.5, (S.t - 8) * .075);
    if (S.quake && S.t === S.quake.at) say(S, "quake");
    tickUnits(S, 1);
    if (S.t % 2 === 0 || S.t < 3) signal(S);
    // Alerts: towers carry it at once; a unit needs a route to 112.
    if (S.alert) for (const p of S.people) {
      if (p.tower) { p.warned ||= S.t; p.base ||= S.t; }
      else if (p.unit && S.route?.has(p.unit)) p.warned ||= S.t;
    }
    for (const p of S.people) {
      if (S.t % 3 === 0 && p.warned && S.scenario !== "quake" && danger(S, p, 2.6)) {
        let b = SAFE[0]; for (const s of SAFE) if (Math.hypot(s[0] - p.x, s[1] - p.y) < Math.hypot(b[0] - p.x, b[1] - p.y)) b = s;
        const d = Math.hypot(b[0] - p.x, b[1] - p.y), v = Math.min(d, .25);
        if (d > .3) { const x = p.x + (b[0] - p.x) / d * v, y = p.y + (b[1] - p.y) / d * v; if (land(at(x, y)) && !(S.fire && S.fire.age[at(x, y)] >= 0)) { p.x = x; p.y = y; if (S.t % 15 === 0) p.hear = S.towers.map(t => hears(t, x, y)); } }
      }
      if (!p.sos && S.R() < .006 && danger(S, p, .7)) { p.sos = 1; S.sos.made++; }
      if (p.sos === 1 && p.tower) { p.sos = 3; S.sos.at112++; }
      else if (p.sos === 1 && p.unit) { p.sos = 2; p.on = p.unit; S.packets.push({ x0: p.x, y0: p.y, from: p.unit, to: p.unit, p, age: 0, leg: "up" }); }
      if (p.sos === 2 && !p.moving && S.route?.has(p.on)) { p.moving = true; S.packets.push({ x0: p.on.x, y0: p.on.y, from: p.on, to: S.route.get(p.on), p, age: 0, leg: "out" }); }
    }
    const moving = S.packets; S.packets = [];
    for (const k of moving) k.age++;
    S.packets.push(...moving.filter(k => {
      if (k.age < 2) return true;
      if (k.leg === "up") return false;
      if (k.to === null) { k.p.sos = 3; S.sos.at112++; }
      else if (live(k.to) && S.route.has(k.to)) { const n = S.route.get(k.to); S.packets.push({ x0: k.to.x, y0: k.to.y, from: k.to, to: n, p: k.p, age: 0, leg: "out" }); }
      else k.p.moving = false; // the hop vanished: the unit still holds the report
      return false;
    }));
    const n = S.people.length, tw = S.people.filter(p => p.tower).length, un = S.people.filter(p => p.unit).length;
    S.hist.push([S.t, tw / n, (tw + un) / n]);
  }
  function warn(S) { if (!S.alert) { S.alert = { t: S.t }; say(S, "alert"); } }
  function stats(S) {
    const n = S.people.length, c = f => S.people.filter(f).length;
    return { n, tower: c(p => p.tower) / n, unit: c(p => p.unit) / n, warned: c(p => p.warned) / n, base: c(p => p.base) / n, unheard: c(p => p.sos === 1), onUnit: c(p => p.sos === 2), at112: c(p => p.sos === 3) };
  }
  return { NX, NY, KM, H, HAND, land, at, VILLAGES, SAFE, TYPES, create, step, place, remove, relink, signal, suggest, suggestRelay, warn, stats, live, wet, coast, river, lteLoss, meshLink, cover };
})();
if (typeof module !== "undefined") module.exports = SIM;
