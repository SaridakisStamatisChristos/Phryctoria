// Drawing, controls and the guided presentation.
{
  const $ = id => document.getElementById(id), { NX, NY, H } = SIM, W = 24, HT = 16;
  const T = {
    el: {
      scen: { fire: "Πυρκαγιά", quake: "Σεισμός", flood: "Πλημμύρα" }, play: ["Συνέχεια", "Παύση"], speed: "Ταχύτητα", other: "English",
      cover: "έχουν σήμα", warned: "έλαβαν την ειδοποίηση", without: "χωρίς μονάδες", sos: "αιτήματα SOS έφτασαν στο 112", wait: n => `${n} περιμένουν σε μονάδα`, unheard: n => `${n} δεν βρίσκουν σήμα`, dot: "Κάθε κουκκίδα είναι μία συσκευή. Η περιοχή είναι φανταστική, 24 × 16 χλμ.",
      tools: "Τοποθέτηση στον χάρτη", type: { case: ["Βαλίτσα", "ιστός 9 μ"], pack: ["Σακίδιο", "ιστός 3 μ"], relay: ["Κόμβος", "μόνο LoRa"] }, left: n => `${n} διαθέσιμα`, auto: "Πρόταση θέσεων", alert: "Ειδοποίηση 112", sent: m => `Εκδόθηκε στο ${m}`,
      chart: "Κάλυψη στον χρόνο", log: "Συμβάντα", noSel: ["Χάρτης", "Επιλέξτε εξοπλισμό και πατήστε στον χάρτη. Πατήστε μια μονάδα για να τη χειριστείτε."],
      mode: { connected: "Συνδεδεμένη: δορυφόρος", mesh: "Αυτόνομη, φτάνει στο 112 μέσω LoRa", isolated: "Αυτόνομη: κρατά τα SOS μέχρι να βρει σύνδεση", low: "Χαμηλή ισχύς", relay: "Αναμετάδοση", setup: m => `Στήσιμο, ${m} λεπτά ακόμη`, dead: "Άδεια μπαταρία" },
      sat: "Δορυφόρος", lte: "Κυψέλη LTE", swap: "Αλλαγή μπαταρίας", del: "Αφαίρεση", bat: "μπαταρία", unit: "Μονάδα", node: "Κόμβος",
      ev: { placed: "ξεκίνησε το στήσιμο", ready: "σε λειτουργία", low: "μπαταρία κάτω από 30%", dead: "έσβησε", tower: "Έπεσε κεραία κινητής", quake: "Σεισμός, πτώση δικτύου", alert: "Το 112 εξέδωσε ειδοποίηση", cut: "έχασε τον δορυφόρο", start: "Αρχή σεναρίου" }, up: "Η κεραία επανήλθε", tw: "Κεραία",
      foot: "Τι υπολογίζει και τι υποθέτει", begin: "Παρουσίαση", next: "Επόμενο", end: "Από την αρχή", min: "λεπτά",
      facts: [["Κάλυψη", "Μοντέλο Hata στα 800 MHz με διόρθωση υπαίθρου και απώλεια από την ισχυρότερη κορυφή (ITU-R P.526). Σε επίπεδο έδαφος η βαλίτσα φτάνει 3,6 χλμ και το σακίδιο 1,9 χλμ."], ["Μονάδες", "Στήσιμο 15 λεπτά η βαλίτσα και 6 το σακίδιο. Κατανάλωση 260 W και 85 W, όπως στο έγγραφο αρχιτεκτονικής."], ["Ανάγκη για SOS", "Τυχαία, κοντά στον κίνδυνο, με σταθερό σπόρο. Δεν προβλέπει θύματα και δεν μετρά ζωές."], ["Δεν περιλαμβάνει", "Συμφόρηση κυψέλης, καιρό, κτίρια και παρεμβολές. Οι πραγματικές τιμές θέλουν μέτρηση στο πεδίο."]]
    },
    en: {
      scen: { fire: "Wildfire", quake: "Earthquake", flood: "Flood" }, play: ["Continue", "Pause"], speed: "Speed", other: "Ελληνικά",
      cover: "have signal", warned: "received the alert", without: "without units", sos: "SOS requests reached 112", wait: n => `${n} waiting on a unit`, unheard: n => `${n} cannot find signal`, dot: "Each dot is one phone. The region is imaginary, 24 × 16 km.",
      tools: "Place on the map", type: { case: ["Case", "9 m mast"], pack: ["Backpack", "3 m mast"], relay: ["Relay", "LoRa only"] }, left: n => `${n} left`, auto: "Suggest positions", alert: "Issue 112 alert", sent: m => `Issued at ${m}`,
      chart: "Coverage over time", log: "Events", noSel: ["Map", "Choose equipment and tap the map. Tap a unit to control it."],
      mode: { connected: "Connected: satellite", mesh: "Isolated, reaches 112 over LoRa", isolated: "Isolated: holds SOS until a link returns", low: "Low power", relay: "Relay", setup: m => `Setting up, ${m} minutes left`, dead: "Battery empty" },
      sat: "Satellite", lte: "LTE cell", swap: "Swap battery", del: "Remove", bat: "battery", unit: "Unit", node: "Relay",
      ev: { placed: "setup started", ready: "running", low: "battery below 30%", dead: "went dark", tower: "Mobile tower lost", quake: "Earthquake, network down", alert: "112 issued an alert", cut: "lost its satellite link", start: "Scenario starts" }, up: "Tower restored", tw: "Tower",
      foot: "What it calculates and what it assumes", begin: "Presentation", next: "Next", end: "Start again", min: "minutes",
      facts: [["Coverage", "Hata model at 800 MHz with a rural correction, plus loss over the worst ridge (ITU-R P.526). On flat ground the case reaches 3.6 km and the backpack 1.9 km."], ["Units", "Setup takes 15 minutes for the case and 6 for the backpack. Loads are 260 W and 85 W, as in the architecture document."], ["SOS demand", "Random, near the hazard, from a fixed seed. It does not predict casualties or count lives."], ["Left out", "Cell congestion, weather, buildings and interference. Real figures need field measurement."]]
    }
  };
  // The guided presentation. Each step sets the scene, then lets time run.
  const STORY = [
    { el: ["Κανονική λειτουργία", "Επτά κεραίες καλύπτουν λιμάνι, χωριά και νησί. Σχεδόν όλοι έχουν σήμα."], en: ["A normal day", "Seven towers cover the port, the villages and the island. Almost everyone has signal."], go() { reset(scen); run = false; } },
    { el: ["Το δίκτυο πέφτει", "Η καταστροφή κόβει ρεύμα και οπτικές ίνες. Οι σκούρες περιοχές δεν έχουν πια σήμα ούτε ειδοποίηση 112."], en: ["The network fails", "The disaster cuts power and fibre. Dark areas have no signal and cannot receive a 112 alert."], go() { reset(scen); ff(40); run = true; rate = 4; } },
    { el: ["Φτάνουν οι φορητές μονάδες", "Το σύστημα προτείνει θέσεις που καλύπτουν τους περισσότερους αποκομμένους. Κάθε βαλίτσα στήνεται σε 15 λεπτά."], en: ["Portable units arrive", "The system suggests positions that reach the most people cut off. Each case takes 15 minutes to set up."], go() { ensure(40); autoPlace(); run = true; rate = 4; } },
    { el: ["Μία ειδοποίηση, σε όλους", "Το 112 εκδίδει ειδοποίηση. Κεραίες και μονάδες τη μεταδίδουν μαζί. Συγκρίνετε με το σημάδι «χωρίς μονάδες»."], en: ["One alert, to everyone", "112 issues an alert. Towers and units broadcast it together. Compare it with the \"without units\" mark."], go() { ensure(58, true); SIM.warn(S); run = true; rate = 2; } },
    { el: ["Χάνεται και ο δορυφόρος", "Δύο μονάδες μένουν χωρίς δορυφόρο. Όπου υπάρχει οπτική επαφή, τα SOS περνούν από μονάδα σε μονάδα με LoRa."], en: ["The satellite link fails too", "Two units lose their satellite link. Where they can see each other, SOS reports hop from unit to unit over LoRa."], go() { ensure(62, true); SIM.warn(S); cutTwo(); run = true; rate = 2; } },
    { el: ["Φτάνουμε και στο τελευταίο κενό", "Μια τέταρτη μονάδα στήνεται χωρίς δορυφόρο εκεί που δεν υπάρχει σήμα. Φτάνει στο 112 μέσω των άλλων. Όπου μια κορυφή κόβει την επαφή, τη γεφυρώνει ένας μικρός κόμβος. Δοκιμάστε τώρα δικές σας κινήσεις."], en: ["Closing the last gap", "A fourth unit is set up without a satellite link where there is no signal. It reaches 112 through the others. Where a ridge blocks the view, a small relay bridges it. Now try your own moves."], go() { ensure(66, true); SIM.warn(S); if (!S.units.some(u => u.type === "relay")) cutTwo(); const c = SIM.suggest(S, "case", 1)[0]; if (c && S.units.filter(u => u.type === "case").length < SIM.TYPES.case.max) { SIM.place(S, "case", c.x, c.y, true).sat = false; SIM.relink(S); } const r = SIM.suggestRelay(S); if (r) SIM.place(S, "relay", r.x, r.y, true); run = true; rate = 2; } }
  ];

  let lang = /^en/i.test(navigator.language) ? "en" : "el", scen = "fire", S, run = true, rate = 2, tool = null, sel = null, stepNo = -1, acc = 0, prev = 0, hover = null;
  const cv = $("map"), g = cv.getContext("2d");
  let cw = 0, base = null, shade = document.createElement("canvas"), wave = document.createElement("canvas");
  shade.width = NX; shade.height = NY; wave.width = NX; wave.height = NY;
  const clock = m => `${m / 60 | 0}:${String(m % 60).padStart(2, "0")}`, pct = v => Math.round(v * 100) + "%";
  const ff = n => { for (let i = 0; i < n; i++) SIM.step(S); };
  const cases = () => S.units.filter(u => u.type !== "relay");

  function reset(k) { scen = k; S = SIM.create(k); S.links = []; S.route = new Map(); SIM.signal(S); S.log = [{ t: 0, k: "start" }]; sel = null; tool = null; shadeKey = ""; }
  function ensure(t, units) { if (S.t < t) { if (units && !cases().length) { ff(Math.max(0, 40 - S.t)); autoPlace(); } ff(Math.max(0, t - S.t)); } else if (units && !cases().length) { autoPlace(); ff(16); } }
  function autoPlace() { const room = SIM.TYPES.case.max - S.units.filter(u => u.type === "case").length; for (const p of SIM.suggest(S, "case", Math.min(3, room))) SIM.place(S, "case", p.x, p.y); }
  function cutTwo() { const c = cases().filter(u => u.sat); c.slice(0, Math.max(0, c.length - 1)).slice(0, 2).forEach(u => { u.sat = false; S.log.unshift({ t: S.t, k: "cut", u }); }); SIM.relink(S); }

  // ---- map ----
  const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);
  function paintBase() {
    const w = Math.min(1440, Math.round(cw * Math.min(2, devicePixelRatio || 1))), h = Math.round(w * HT / W), c = document.createElement("canvas"); c.width = w; c.height = h;
    const x = c.getContext("2d"), im = x.createImageData(w, h);
    const sample = (u, v) => { u = Math.max(0, Math.min(NX - 1.001, u)); v = Math.max(0, Math.min(NY - 1.001, v)); const i = u | 0, j = v | 0, a = u - i, b = v - j, k = j * NX + i; return (H[k] * (1 - a) + H[k + 1] * a) * (1 - b) + (H[k + NX] * (1 - a) + H[k + NX + 1] * a) * b; };
    const low = [226, 214, 172], mid = [160, 158, 104], high = [122, 104, 84], top = [214, 206, 192], s0 = [27, 112, 130], s1 = [14, 72, 90];
    for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) {
      const u = i / w * NX - .5, v = j / h * NY - .5, e = sample(u, v), p = (j * w + i) * 4; let col;
      if (e < 1) { const near = Math.max(sample(u - 3, v), sample(u + 3, v), sample(u, v - 3), sample(u, v + 3), sample(u - 6, v), sample(u + 6, v)); col = mix(s1, s0, Math.min(1, near / 12)); if (near > 1 && sample(u - 1.2, v) + sample(u + 1.2, v) + sample(u, v - 1.2) + sample(u, v + 1.2) > 1) col = [150, 205, 200]; }
      else {
        col = e < 260 ? mix(low, mid, e / 260) : e < 700 ? mix(mid, high, (e - 260) / 440) : mix(high, top, Math.min(1, (e - 700) / 400));
        const dx = sample(u + 1, v) - sample(u - 1, v), dy = sample(u, v + 1) - sample(u, v - 1), l = Math.hypot(dx, dy, 130), lit = (dx * .55 + dy * .6 + 130 * .58) / l;
        col = col.map(q => q * (.42 + .98 * Math.max(0, lit)));
      }
      im.data[p] = col[0]; im.data[p + 1] = col[1]; im.data[p + 2] = col[2]; im.data[p + 3] = 255;
    }
    x.putImageData(im, 0, 0);
    x.strokeStyle = "rgba(40,125,140,.9)"; x.lineWidth = w / 480; x.beginPath(); for (let a = 5; a < 19; a += .1) x.lineTo(a / W * w, SIM.river(a) / HT * h); x.stroke();
    base = c;
  }
  let shadeKey = "";
  function paintShade() { // dark where no phone can connect
    const live = S.units.filter(u => u.cov && u.lte && SIM.live(u)), key = S.towers.map(t => +t.up).join("") + live.map(u => u.id).join();
    if (key === shadeKey) return; shadeKey = key;
    const x = shade.getContext("2d"), im = x.createImageData(NX, NY);
    for (let c = 0; c < NX * NY; c++) {
      const tw = S.towers.some(t => t.up && t.cov[c]), un = !tw && live.some(u => u.cov[c]), p = c * 4;
      if (un) { im.data[p] = 255; im.data[p + 1] = 150; im.data[p + 2] = 60; im.data[p + 3] = 62; }
      else if (!tw) { im.data[p] = 6; im.data[p + 1] = 26; im.data[p + 2] = 34; im.data[p + 3] = 168; }
    }
    // Soften the 100 m cells. Colours are weighted by opacity so edges stay clean.
    const a = im.data, b = new Uint8ClampedArray(a);
    for (let j = 1; j < NY - 1; j++) for (let i = 1; i < NX - 1; i++) {
      let r = 0, q = 0, l = 0, o = 0; for (let v = -1; v < 2; v++) for (let u = -1; u < 2; u++) { const p = ((j + v) * NX + i + u) * 4, w = b[p + 3]; r += b[p] * w; q += b[p + 1] * w; l += b[p + 2] * w; o += w; }
      const p = (j * NX + i) * 4; if (o) { a[p] = r / o; a[p + 1] = q / o; a[p + 2] = l / o; } a[p + 3] = o / 9;
    }
    x.putImageData(im, 0, 0);
  }
  function paintHazard() {
    const x = wave.getContext("2d"), im = x.createImageData(NX, NY);
    if (S.fire) for (let c = 0; c < NX * NY; c++) { const a = S.fire.age[c]; if (a < 0) continue; const p = c * 4, hot = a < 40; im.data.set(hot ? [255, 70 + 90 * (1 - a / 40), 10, 235] : [38, 24, 18, 205], p); }
    if (S.water) for (let c = 0; c < NX * NY; c++) if (SIM.wet(S, c) && SIM.land(c)) im.data.set([52, 142, 170, 215], c * 4);
    x.putImageData(im, 0, 0);
  }
  function text(s, x, y, size, weight, fill, align) { g.font = `${weight} ${size}px Commissioner, system-ui, sans-serif`; g.textAlign = align || "center"; g.lineWidth = 3.5; g.lineJoin = "round"; g.strokeStyle = "rgba(8,46,55,.85)"; g.strokeText(s, x, y); g.fillStyle = fill; g.fillText(s, x, y); }
  function mast(x, y, k, up, sel) {
    g.save(); g.translate(x, y); g.lineCap = "round";
    for (const [col, lw] of [["#082e37", 5.5 * k], [up ? "#fff" : "#8fa3a3", 2 * k]]) { g.strokeStyle = col; g.lineWidth = lw; g.beginPath(); g.moveTo(0, -20 * k); g.lineTo(-6 * k, 2 * k); g.moveTo(0, -20 * k); g.lineTo(6 * k, 2 * k); g.moveTo(-4 * k, -6 * k); g.lineTo(4 * k, -6 * k); g.stroke(); }
    if (!up) { g.strokeStyle = "#ff6b2c"; g.lineWidth = 2.4 * k; g.beginPath(); g.moveTo(-6 * k, -24 * k); g.lineTo(6 * k, -13 * k); g.moveTo(6 * k, -24 * k); g.lineTo(-6 * k, -13 * k); g.stroke(); }
    g.restore();
  }
  function beacon(u, x, y, k, now) {
    const on = SIM.live(u), me = u === sel, still = matchMedia("(prefers-reduced-motion:reduce)").matches;
    if (on && u.type !== "relay") { const f = still ? .4 : now / 1800 % 1; g.strokeStyle = `rgba(255,107,44,${(1 - f) * .9})`; g.lineWidth = 2; g.beginPath(); g.arc(x, y - 16 * k, 5 + 22 * f * k, 0, 7); g.stroke(); }
    g.fillStyle = "#082e37"; g.strokeStyle = me ? "#fff" : "#082e37"; g.lineWidth = 3;
    if (u.type === "relay") { g.beginPath(); g.moveTo(x, y - 11 * k); g.lineTo(x + 9 * k, y); g.lineTo(x, y + 9 * k); g.lineTo(x - 9 * k, y); g.closePath(); g.stroke(); g.fillStyle = on ? "#ffd9b8" : "#8fa3a3"; g.fill(); return; }
    const w = u.type === "case" ? 11 * k : 8 * k; // case with a mast and a fire at the top
    g.beginPath(); g.roundRect(x - w, y - 5 * k, 2 * w, 12 * k, 3); g.stroke(); g.fillStyle = on ? "#ff6b2c" : "#8fa3a3"; g.fill();
    g.strokeStyle = "#082e37"; g.lineWidth = 5; g.beginPath(); g.moveTo(x, y - 5 * k); g.lineTo(x, y - 17 * k); g.stroke(); g.strokeStyle = "#fff"; g.lineWidth = 2; g.stroke();
    g.beginPath(); g.arc(x, y - 18 * k, 4.4 * k, 0, 7); g.fillStyle = "#082e37"; g.fill(); g.beginPath(); g.arc(x, y - 18 * k, 3 * k, 0, 7); g.fillStyle = on ? "#ffe0a8" : "#8fa3a3"; g.fill();
    if (!u.ready) { const f = 1 - (u.readyAt - S.t) / SIM.TYPES[u.type].setup; g.strokeStyle = "#fff"; g.lineWidth = 3; g.beginPath(); g.arc(x, y, 19 * k, -Math.PI / 2, -Math.PI / 2 + f * 2 * Math.PI); g.stroke(); }
    else if (!u.sat && on) text("✕", x + w + 7, y - 6 * k, 13, 800, S.route.has(u) ? "#ffe0a8" : "#ff8f5f");
  }
  function draw(now) {
    const w = cw, h = cw * HT / W, sx = w / W, k = Math.max(.72, Math.min(1.25, w / 800)), small = w < 520;
    g.setTransform(cv.width / w, 0, 0, cv.width / w, 0, 0); g.imageSmoothingEnabled = true; g.drawImage(base, 0, 0, w, h);
    paintShade(); g.drawImage(shade, 0, 0, w, h); g.drawImage(wave, 0, 0, w, h);
    if (S.quake && S.t >= S.quake.at) { const x = S.quake.x * sx, y = S.quake.y * sx; g.strokeStyle = "rgba(255,107,44,.75)"; for (const r of [1, 2.2, 3.7]) { g.lineWidth = 3.2 - r * .6; g.beginPath(); g.arc(x, y, r * sx, 0, 7); g.stroke(); } }
    for (const p of S.people) {
      const x = p.x * sx, y = p.y * sx, on = p.tower || p.unit;
      if (p.sos === 1 || p.sos === 2) { g.beginPath(); g.arc(x, y, 5.2 * k, 0, 7); g.fillStyle = p.sos === 1 ? "#d3200b" : "#ff6b2c"; g.fill(); g.strokeStyle = "#fff"; g.lineWidth = 1.6; g.stroke(); continue; }
      g.beginPath(); g.arc(x, y, 2.3 * k, 0, 7); g.fillStyle = p.warned ? "#ffb27a" : on ? "#fff" : "#0a2229"; g.fill(); g.strokeStyle = on || p.warned ? "rgba(8,46,55,.8)" : "rgba(255,255,255,.55)"; g.lineWidth = .9; g.stroke();
    }
    g.setLineDash([7, 5]); for (const l of S.links || []) { g.strokeStyle = S.route.has(l.a) ? "rgba(255,224,168,.95)" : "rgba(255,255,255,.45)"; g.lineWidth = 2; g.beginPath(); g.moveTo(l.a.x * sx, l.a.y * sx); g.lineTo(l.b.x * sx, l.b.y * sx); g.stroke(); } g.setLineDash([]);
    for (const v of SIM.VILLAGES) text(v[lang], v.x * sx, v.y * sx + (v.n / 95 + .35) * sx * .62 + 14, small ? 11.5 : 14, 600, "#fff");
    for (const t of S.towers) mast(t.x * sx, t.y * sx, k, t.up);
    for (const u of S.units) beacon(u, u.x * sx, u.y * sx, k, now);
    for (const q of S.packets) { const f = Math.min(1, (q.age + acc) / 2), x0 = q.x0 * sx, y0 = q.y0 * sx, x1 = q.to ? q.to.x * sx : x0, y1 = q.to ? q.to.y * sx : -10; const x = x0 + (x1 - x0) * f, y = y0 + (y1 - y0) * f; g.beginPath(); g.arc(x, y, 4 * k, 0, 7); g.fillStyle = "#fff"; g.fill(); g.strokeStyle = "#ff6b2c"; g.lineWidth = 2.4; g.stroke(); }
    if (tool && hover) { g.globalAlpha = .6; const r = { case: 3.6, pack: 1.9, relay: .6 }[tool]; g.strokeStyle = "#fff"; g.lineWidth = 2; g.beginPath(); g.arc(hover.x * sx, hover.y * sx, r * sx, 0, 7); g.stroke(); g.globalAlpha = 1; }
    text(clock(S.t), 14, 30, 24, 800, "#fff", "left");
  }

  // ---- panel ----
  const put = (e, html) => { if (e._h !== html) { e._h = html; e.innerHTML = html; } };
  const name = u => `${u.type === "relay" ? T[lang].node : T[lang].unit} ${u.id}`;
  function panel() {
    const t = T[lang], s = SIM.stats(S), all = s.unheard + s.onUnit + s.at112, seg = (v, c) => `<i style="width:${v * 100}%;background:${c}"></i>`;
    const mark = (v, show) => show ? `<i style="position:absolute;left:calc(${v * 100}% - 2px);width:4px;background:#0c3f4a;box-shadow:0 0 0 1px #fff"></i>` : "";
    put($("kpi"), `<div><div class="r"><b>${pct(s.tower + s.unit)}</b><span>${t.cover}</span></div><div class="bar">${seg(s.tower, "#fff")}${seg(s.unit, "var(--fire)")}${mark(s.tower, s.unit > 0)}</div><span class="small">${pct(s.tower)} ${t.without}</span></div>` +
      `<div><div class="r"><b>${pct(s.warned)}</b><span>${t.warned}</span></div><div class="bar">${seg(s.warned, "#ffb27a")}${mark(s.base, s.warned > s.base)}</div><span class="small">${pct(s.base)} ${t.without}</span></div>` +
      `<div><div class="r"><b>${s.at112} / ${all}</b><span>${t.sos}</span></div><div class="bar">${all ? seg(s.at112 / all, "#8fd8c0") + seg(s.onUnit / all, "var(--fire)") + seg(s.unheard / all, "#d3200b") : ""}</div><span class="small">${t.wait(s.onUnit)}, ${t.unheard(s.unheard)}</span></div><span class="small">${t.dot}</span>`);
    put($("tools"), Object.entries(t.type).map(([k, [a, b]]) => { const left = SIM.TYPES[k].max - S.units.filter(u => u.type === k).length; return `<button data-tool="${k}" aria-pressed="${tool === k}" ${left ? "" : "disabled"}>${a}<small>${b}</small><small>${t.left(left)}</small></button>`; }).join(""));
    $("alert").textContent = S.alert ? t.sent(clock(S.alert.t)) : t.alert; $("alert").disabled = !!S.alert;
    if (sel && !S.units.includes(sel)) sel = null;
    if (sel) {
      const T0 = SIM.TYPES[sel.type], m = !sel.ready ? t.mode.setup(sel.readyAt - S.t) : sel.wh <= 0 ? t.mode.dead : t.mode[sel.mode || "relay"];
      put($("sel"), `<h3>${name(sel)}, ${t.type[sel.type][0]}</h3><p>${m}</p><p class="small">${pct(sel.wh / T0.wh)} ${t.bat}</p><div class="seg">${sel.type === "relay" ? "" : `<button data-act="sat" aria-pressed="${sel.sat}">${t.sat}</button><button data-act="lte" aria-pressed="${sel.lte}">${t.lte}</button>`}<button data-act="swap">${t.swap}</button><button data-act="del">${t.del}</button></div>`);
    } else put($("sel"), `<h3>${t.noSel[0]}</h3><p class="small">${t.noSel[1]}</p>`);
    put($("log"), S.log.slice(0, 7).map(e => `<li><b>${clock(e.t)}</b> ${e.u ? name(e.u) + ": " : ""}${e.k === "up" ? t.up : t.ev[e.k]}</li>`).join(""));
    $("play").textContent = t.play[+run]; $("speed").textContent = `${t.speed} ${rate}×`;
    chart();
  }
  function chart() {
    const e = $("chart"), w = e.clientWidth, h = 96, D = S.hist, t = T[lang]; if (!w || D.length < 2) return put(e, "");
    const end = Math.max(60, S.t), x = m => m / end * (w - 34), y = v => 8 + (1 - v) * 66, line = i => D.map((d, n) => (n ? "L" : "M") + x(d[0]).toFixed(1) + " " + y(d[i]).toFixed(1)).join(""), L = D.at(-1);
    e.setAttribute("viewBox", `0 0 ${w} ${h}`);
    put(e, `<path d="${line(2)}L${x(S.t)} 74L${x(1)} 74Z" fill="rgba(255,107,44,.3)"/><path d="${line(1)}L${x(S.t)} 74L${x(1)} 74Z" fill="#0c3f4a"/><path d="${line(1)}" fill="none" stroke="#fff" stroke-width="2"/><path d="${line(2)}" fill="none" stroke="#ff6b2c" stroke-width="2.5"/><path d="M0 74H${w}" stroke="#2b6672"/>` +
      `<text x="${x(S.t) + 5}" y="${y(L[2]) + 4}" font-size="13" fill="#ff9a6b">${pct(L[2])}</text>${L[2] - L[1] > .2 ? `<text x="${x(S.t) + 5}" y="${y(L[1]) + 4}" font-size="13" fill="#fff">${pct(L[1])}</text>` : ""}<text x="0" y="91" font-size="13" fill="#b4cdce">0:00</text><text x="${x(end)}" y="91" text-anchor="end" font-size="13" fill="#b4cdce">${clock(end)}</text>`);
  }
  function labels() {
    const t = T[lang]; document.documentElement.lang = lang; $("lang").textContent = t.other;
    put($("scen"), Object.entries(t.scen).map(([k, v]) => `<button data-scen="${k}" aria-pressed="${k === scen}">${v}</button>`).join(""));
    $("auto").textContent = t.auto; $("ht").textContent = t.tools; $("hc").textContent = t.chart; $("hl").textContent = t.log; $("fh").textContent = t.foot; cv.setAttribute("aria-label", t.noSel.join(". "));
    put($("fl"), t.facts.map(([a, b]) => `<li><b>${a}</b>${b}</li>`).join(""));
    const s = STORY[Math.max(0, stepNo)][lang], free = stepNo < 0;
    $("st").textContent = free ? { el: "Τι γίνεται όταν χαθεί το δίκτυο;", en: "What happens when the network goes down?" }[lang] : s[0];
    $("sp").textContent = free ? { el: "Το σενάριο ήδη τρέχει, με μονάδες στο πεδίο. Πατήστε «Παρουσίαση» για έξι βήματα από την αρχή, ή δοκιμάστε μόνοι σας.", en: "The scenario is already running with units in the field. Press Presentation for six steps from the start, or try it yourself." }[lang] : s[1];
    $("next").textContent = free ? t.begin : stepNo < STORY.length - 1 ? `${t.next} ${stepNo + 1}/${STORY.length}` : t.end; $("prev").hidden = stepNo < 1; $("prev").setAttribute("aria-label", { el: "Προηγούμενο", en: "Previous" }[lang]);
  }
  function refresh() { paintHazard(); labels(); panel(); }
  function goto(n) { stepNo = n; // each step can be entered from anywhere
    if (n < 2) STORY[n].go(); else { if (S.t < 40 || S.t > 130 || n === 2) { reset(scen); ff(40); } for (let i = 2; i <= n; i++) if (i === n) STORY[i].go(); }
    refresh(); }
  function opening() { reset(scen); ff(40); autoPlace(); ff(18); SIM.warn(S); ff(4); stepNo = -1; run = true; rate = 1; refresh(); }

  $("scen").onclick = e => { const k = e.target.dataset.scen; if (!k) return; scen = k; if (stepNo < 0) opening(); else goto(Math.min(stepNo, 1)); };
  $("play").onclick = () => { run = !run; panel(); };
  $("speed").onclick = () => { rate = { 1: 2, 2: 4, 4: 8, 8: 1 }[rate]; panel(); };
  $("lang").onclick = () => { lang = lang === "el" ? "en" : "el"; refresh(); };
  $("next").onclick = () => goto(stepNo >= STORY.length - 1 ? 0 : stepNo + 1);
  $("prev").onclick = () => goto(stepNo - 1);
  $("auto").onclick = () => { autoPlace(); run = true; refresh(); };
  $("alert").onclick = () => { SIM.warn(S); run = true; refresh(); };
  $("tools").onclick = e => { const b = e.target.closest("[data-tool]"); if (b) { tool = tool === b.dataset.tool ? null : b.dataset.tool; panel(); } };
  $("sel").onclick = e => {
    const a = e.target.dataset.act, u = sel; if (!a || !u) return;
    if (a === "del") SIM.remove(S, u); else if (a === "swap") u.wh = SIM.TYPES[u.type].wh; else u[a] = !u[a];
    SIM.relink(S); SIM.signal(S); shadeKey = ""; refresh();
  };
  const spot = e => { const r = cv.getBoundingClientRect(); return { x: (e.clientX - r.left) / r.width * W, y: (e.clientY - r.top) / r.height * HT, k: W / r.width }; };
  cv.onpointermove = e => hover = e.pointerType === "mouse" ? spot(e) : null; cv.onpointerleave = () => hover = null;
  cv.onclick = e => {
    const p = spot(e), hit = (o, up) => Math.hypot(o.x - p.x, o.y - p.y - up * p.k) < 22 * p.k;
    if (tool) { if (SIM.land(SIM.at(p.x, p.y))) { sel = SIM.place(S, tool, p.x, p.y); tool = null; run = true; } }
    else { const u = S.units.find(o => hit(o, 6)), t = S.towers.find(o => hit(o, 9)); if (u) sel = u; else if (t) { t.up = !t.up; if (t.up) t.dies = null; S.log.unshift({ t: S.t, k: t.up ? "up" : "tower" }); SIM.signal(S); } else sel = null; }
    refresh();
  };
  addEventListener("keydown", e => { if (e.target.closest("button,input")) return; if (e.key === "ArrowRight" || e.key === "PageDown") $("next").click(); else if ((e.key === "ArrowLeft" || e.key === "PageUp") && stepNo > 0) $("prev").click(); else if (e.key === " ") { e.preventDefault(); $("play").click(); } });

  function size() { const w = cv.clientWidth; if (!w || w === cw) return; cw = w; const d = Math.min(2, devicePixelRatio || 1); cv.width = Math.round(w * d); cv.height = Math.round(w * d * HT / W); paintBase(); }
  const mapRO = new ResizeObserver(size); mapRO.observe(cv);
  function frame(now) {
    const dt = Math.min(.1, (now - prev) / 1000); prev = now;
    if (run && !document.hidden) { acc += dt * rate; let n = 0; while (acc >= 1 && n++ < 3) { acc--; SIM.step(S); } if (n) { paintHazard(); panel(); } if (S.t > 360) { run = false; panel(); } }
    if (base) draw(now); requestAnimationFrame(frame);
  }
  const h = window.claude?.hot; h?.snapshot?.(() => ({ lang, scen }));
  const boot = d => { if (d?.lang) lang = d.lang; if (d?.scen) scen = d.scen; size(); opening(); requestAnimationFrame(frame); };
  h?.ready ? h.ready(boot) : boot(h?.data);
}
