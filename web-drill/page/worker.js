// Runs the units, the 112 desk and the event away from the page, so a forecast
// never freezes the screen. The page joins this file to the compiled core.
let drill = null, playing = false, speed = 180, last = 0, owed = 0, shown = "", asked = {}, end = 4 * 3600;

function show(force) {
  const view = drill.view();
  if (force || view !== shown) {
    shown = view;
    const ground = drill.ground();
    postMessage({ view, ground, playing }, [ground.buffer]);
  }
  return view;
}
function start(o) {
  drill?.free();
  drill = new wasm_bindgen.Drill(o.scenario, o.seed, o.begun);
  asked = {};
  playing = false;
  owed = 0;
  if (o.scenario === "wildfire") drill.ignite();
  postMessage({ heights: drill.heights(), fuel: drill.fuel() });
  show(true);
}
function beat() {
  if (!playing) return;
  const now = performance.now();
  // After a long pause or a slow forecast, go on rather than catch up at once.
  owed += Math.min(now - last, 250) / 1000 * speed;
  last = now;
  const steps = Math.floor(owed / 5);
  if (steps) {
    drill.run(steps * 5);
    owed -= steps * 5;
    const v = JSON.parse(show());
    const stop = ask(v) || v.at >= end;
    if (stop) { playing = false; postMessage({ playing, asks: v.at < end }); return; }
  }
  setTimeout(beat, 60);
}
/** Stop once for each new alert the officers should decide on. */
function ask(v) {
  const d = v.draft && v.draft.alert;
  if (!d || !d.text) return false;
  const key = d.kind;
  if (asked[key]) return false;
  return (asked[key] = true);
}
onmessage = async ({ data: m }) => {
  try {
    if (m.core) { await wasm_bindgen({ module_or_path: m.core }); start(m.start); return; }
    if (m.start) start(m.start);
    if (m.speed) speed = m.speed;
    if (m.play != null && m.play !== playing) {
      playing = m.play;
      last = performance.now();
      if (playing) beat();
      postMessage({ playing });
    }
    if (m.sign != null) { drill.sign(m.sign); show(true); }
    if (m.wind) drill.set_wind(m.wind[0], m.wind[1]);
    if (m.rain != null) drill.set_rain(m.rain);
    if (m.satellite != null) { drill.set_satellite(m.satellite); show(true); }
    if (m.ignite) postMessage({ lit: drill.ignite(m.ignite[0], m.ignite[1]) });
  } catch (e) {
    playing = false;
    postMessage({ error: String(e.message || e), playing });
  }
};
