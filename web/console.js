// The operator's view: unit health, reports and alerts. Works with no internet.
(function () {
  "use strict";
  var P = window.PH;
  var T = {
    el: { other: "English", mode: "Λειτουργία", bat: "Μπαταρία", queue: "Σε αναμονή", air: "Χρόνος LoRa", map: "Αναφορές γύρω από τη μονάδα", mapDesk: "Αναφορές στον χάρτη", reports: "Αναφορές", none: "Καμία αναφορά ακόμη.", links: "Συνδέσεις", onair: "Σε εκπομπή", noair: "Καμία ειδοποίηση σε εκπομπή.",
      auto: "Αυτόματα", keys: "Κλειδιά", role: { national: "112", field: "αξιωματικός", unit: "μονάδα", centre: "κέντρο 112" }, order: "Υπογεγραμμένη εντολή", orderHint: "Επικολλήστε ειδοποίηση ή ανάκληση κλειδιού", push: "Έλεγχος και αποδοχή", done: { new: "Έγινε δεκτή.", duplicate: "Υπάρχει ήδη." }, note: "Μήνυμα προς τον πολίτη (θα το δει)", go: "Καταγραφή απάντησης", people: ["άτομο", "άτομα"], injured: ["τραυματίας", "τραυματίες"], at: "μπαταρία", doubt: "πολλές από τον ίδιο αποστολέα", group: "πιθανόν ίδιο συμβάν", voice: "κλήση", nopos: "χωρίς θέση",
      clock: "Το ρολόι της μονάδας είναι λάθος. Ώσπου να διορθωθεί, δεν μπορεί να ελέγξει ούτε να εκπέμψει ειδοποιήσεις.", lost: "Χάθηκε η επαφή με τη μονάδα. Τα στοιχεία είναι παλιά.", north: "Β", by: "από", km: "χλμ", m: "μ", noplot: "χωρίς θέση", sel: "Επιλέξτε σύνδεση για να την ανοίξετε ή να την κλείσετε.",
      sens: "Αισθητήρες", lvl: { normal: "κανονικό", watch: "προσοχή", warning: "συναγερμός" }, quiet: "δεν απαντά", never: "καμία μέτρηση ακόμη", one: "Ένας αισθητήρας. Ελέγξτε το πριν ειδοποιήσετε.", two: "Συμφωνούν περισσότεροι αισθητήρες.", eye: "Μία κάμερα. Δείτε την εικόνα πριν ειδοποιήσετε.", way: "Κατεύθυνση", nowhere: "Η κάμερα ξέρει μόνο την κατεύθυνση. Δηλώστε το σημείο στον χάρτη, αν το γνωρίζετε.", wrong: "Δεν είναι φωτιά, ή έσβησε", pic: "Τι είδε η κάμερα", cams: "Κάμερες", sees: { smoke: "καπνός", heat: "θερμότητα", water: "στάθμη νερού" }, works: "λειτουργεί", energy: "Ενέργεια", left: "Αντέχει χωρίς ήλιο", hours: "ώρες", bat: "Μπαταρία", sun: "Ήλιος", use: "Κατανάλωση", into: "φορτίζει", outof: "εκφορτίζεται", below: "σβήνει κάτω από", stays: "μένει πάντα", gen: "Γεννήτρια", genAuto: "ξεκινά μόνη της κάτω από", genHand: "ξεκινά μόνο με το χέρι", choice: { auto: "Αυτόματα", on: "Ανοιχτό", off: "Κλειστό" }, blind: "Ο μετρητής δεν απαντά.", vhf: "Χρόνος VHF", sugg: "Πρόταση για υπογραφή από δύο αξιωματικούς", nsens: ["αισθητήρας", "αισθητήρες"], notme: "Η μονάδα δεν ειδοποιεί ποτέ μόνη της τον κόσμο.",
      who: "Ποιοι κινδυνεύουν", none1: "Η πρόβλεψη δεν δείχνει ακόμη κάποιον οικισμό σε κίνδυνο.", wait: "Η πρόβλεψη χρειάζεται μέτρηση ανέμου ή βροχής.", cols: ["Τόπος", "Πιθανότητα", "Νωρίτερα", "Πιθανότερο"], now: "τώρα", later: "μετά από 3 ώρες", made: "Πρόβλεψη των", residents: "κάτοικοι", wind: "άνεμος", seen: ["Δήλωση φωτιάς στον χάρτη", "Πατήστε στο σημείο της φωτιάς"], from: "Πρόβλεψη από αυτή την αναφορά", shut: "Η φωτιά έσβησε", told: "Αναφορά, χωρίς αισθητήρα. Ελέγξτε το πριν ειδοποιήσετε.", crest: "Αιχμή ποταμού", around: "γύρω στις", drill: "ΑΣΚΗΣΗ. Κάθε ειδοποίηση φεύγει με σήμανση άσκησης.", zone: "Μπορεί να φτάσει σε", h: "ώρ.",
      cell: "Δίκτυο 5G διασωστών", cellGo: ["Έναρξη εκπομπής", "Διακοπή εκπομπής"], cellIs: { off: "Κλειστό.", starting: "Ξεκινά…", stopping: "Σταματά…", low: "Κλειστό λόγω χαμηλής μπαταρίας. Θα ανοίξει μόνο του.", on: "Εκπέμπει" }, phones: ["κινητό", "κινητά"] },
    en: { other: "Ελληνικά", mode: "Mode", bat: "Battery", queue: "Waiting", air: "LoRa airtime", map: "Reports around the unit", mapDesk: "Reports on the map", reports: "Reports", none: "No reports yet.", links: "Links", onair: "On air", noair: "No alert on air.",
      auto: "Automatic", keys: "Keys", role: { national: "112", field: "officer", unit: "unit", centre: "112 centre" }, order: "Signed order", orderHint: "Paste an alert or a key revocation", push: "Check and accept", done: { new: "Accepted.", duplicate: "Already here." }, note: "Message to the person (they will see it)", go: "Record the answer", people: ["person", "people"], injured: ["injured", "injured"], at: "battery", doubt: "many from one sender", group: "may be the same incident", voice: "call", nopos: "no position",
      clock: "The unit's clock is wrong. Until it is set, it can neither check nor broadcast alerts.", lost: "Contact with the unit is lost. These figures are old.", north: "N", by: "by", km: "km", m: "m", noplot: "without a position", sel: "Select a link to switch it on or off.",
      sens: "Sensors", lvl: { normal: "normal", watch: "watch", warning: "alarm" }, quiet: "not answering", never: "no reading yet", one: "One sensor. Check it before you warn anyone.", two: "More than one sensor agrees.", eye: "One camera. Look at the picture before you warn anyone.", way: "Direction", nowhere: "The camera knows only the direction. Mark the place on the map if you know it.", wrong: "No fire, or it is out", pic: "What the camera saw", cams: "Cameras", sees: { smoke: "smoke", heat: "heat", water: "water level" }, works: "working", energy: "Energy", left: "Lasts without sun", hours: "hours", bat: "Battery", sun: "Sun", use: "In use", into: "charging", outof: "discharging", below: "goes off below", stays: "always on", gen: "Generator", genAuto: "starts by itself below", genHand: "starts by hand only", choice: { auto: "Auto", on: "On", off: "Off" }, blind: "The meter does not answer.", vhf: "VHF airtime", sugg: "Suggestion for two officers to sign", nsens: ["sensor", "sensors"], notme: "The unit never warns the public by itself.",
      who: "Who is in danger", none1: "The forecast shows no settlement in danger yet.", wait: "The forecast needs a wind or rain reading.", cols: ["Place", "Chance", "Earliest", "Most likely"], now: "now", later: "after 3 hours", made: "Forecast of", residents: "residents", wind: "wind", seen: ["Mark a fire on the map", "Tap where the fire is"], from: "Forecast from this report", shut: "The fire is out", told: "A report, no sensor. Check it before you warn anyone.", crest: "River crest", around: "around", drill: "EXERCISE. Every warning goes out marked as an exercise.", zone: "May be reached within", h: "h",
      cell: "Responder 5G network", cellGo: ["Start transmitting", "Stop transmitting"], cellIs: { off: "Off.", starting: "Starting…", stopping: "Stopping…", low: "Off because the battery is low. It will come back by itself.", on: "On air" }, phones: ["phone", "phones"] }
  };

  window.mountConsole = function (root, api, opt) {
    opt = opt || {};
    var lang = opt.lang || "el", snap = null, open = null, lost = false, error = "", said = "", busy = false;
    var pics = {}, here = opt.here || null, aim = false, view = null; // unit position, else the middle of the reports
    root.innerHTML = '<div class="ops"><header><h1 data-r="name"></h1><div class="gauges" data-r="gauges"></div><button type="button" data-do="lang"></button></header><p class="err" role="alert" data-r="err"></p><div data-r="alarms" role="alert"></div><div class="grid"><div><section><h2 data-t="map"></h2><div data-r="plot"></div><p data-r="mark"></p></section><section><h2 data-t="onair"></h2><div data-r="air"></div></section><section><h2 data-t="links"></h2><div class="linkrow" data-r="links"></div><p class="small" data-t="sel"></p></section><section data-r="sensors" hidden></section><section data-r="energy" hidden></section><section data-r="cell" hidden></section><section><h2 data-t="order"></h2><form data-order><textarea id="order" rows="2" required spellcheck="false" autocomplete="off"></textarea><button class="go" data-t="push"></button><p role="status" data-r="said"></p></form></section><section><h2 data-t="keys"></h2><div data-r="keys"></div></section></div><section class="reports"><h2 data-t="reports"></h2><div data-r="list"></div></section></div></div>';
    var last = {};
    function put(name, html) { if (last[name] !== html) { last[name] = html; root.querySelector("[data-r=" + name + "]").innerHTML = html; } }
    function w(k) { return P.word(lang, k); }

    function foresee(id) { return snap.forecast && snap.forecast.list.find(function (f) { return f.detection === id; }); }
    function risks(d, t) {
      if (!snap.forecast || (d.hazard !== "wildfire" && d.hazard !== "flood")) return "";
      var f = foresee(d.id);
      if (!f) return "<p>" + t.wait + "</p>";
      var when = function (s) { return s == null ? t.later : s <= snap.now ? t.now : P.clock(s); };
      return "<p><b>" + t.who + "</b> <small>" + t.made + " " + P.clock(f.made) + (f.wind && d.hazard === "wildfire" ? " · " + t.wind + " " + Math.round(f.wind.speed * 3.6) + " " + t.km + "/" + t.h : "") + "</small></p>" + (f.risks.length ? '<table class="risks"><thead><tr>' + t.cols.map(function (c) { return "<th>" + c + "</th>"; }).join("") + "</tr></thead><tbody>" + f.risks.map(function (r) {
        return "<tr" + (r.chance >= 30 ? ' class="hot"' : "") + "><td>" + P.esc(r.place) + "<small>" + r.people + " " + t.residents + "</small></td><td>" + r.chance + "%</td><td>" + when(r.soonest) + "</td><td>" + when(r.likely) + "</td></tr>";
      }).join("") + "</tbody></table>" : d.hazard === "flood" && f.crests.length ? "" : "<p>" + t.none1 + "</p>") + f.crests.map(function (x) {
        var g = snap.sensors && snap.sensors.list.find(function (s) { return s.id === x.gauge; });
        return "<p>" + t.crest + (g ? ", " + P.esc(g.name) : "") + ": <b>" + Math.round(x.flow[0]) + "–" + Math.round(x.flow[2]) + " m³/s</b> " + t.around + " " + P.clock(x.at[1]) + "</p>";
      }).join("");
    }
    // Ground the fire or the water may reach, later hours first so that sooner ones lie on top.
    function zones(c, k) {
      var g = snap.forecast.grid, m = Math.cos(c.lat_e6 / 1e6 * Math.PI / 180);
      var X = function (lon) { return (200 + (lon * 1e6 - c.lon_e6) * 0.11132 * m * k).toFixed(1); }, Y = function (lat) { return (200 - (lat * 1e6 - c.lat_e6) * 0.11132 * k).toFixed(1); };
      var out = snap.forecast.list.map(function (f) {
        return f.zones.slice().reverse().map(function (z) {
          var d = z.cells.map(function (r) {
            var a = X(g.corner[1] + r[1] * g.step[1]), b = X(g.corner[1] + (r[2] + 1) * g.step[1]), lo = Y(g.corner[0] + r[0] * g.step[0]), hi = Y(g.corner[0] + (r[0] + 1) * g.step[0]);
            return "M" + a + " " + lo + "H" + b + "V" + hi + "H" + a + "z";
          }).join("");
          return '<path d="' + d + '" fill="var(--' + (f.hazard === "flood" ? "sea" : "fire") + ')" opacity="' + [0.55, 0.3, 0.2, 0.12][z.within_min / 60] + '"/>';
        }).join("");
      }).join("");
      var river = (snap.forecast.river || []).map(function (p, i) { return (i ? "L" : "M") + X(p.lon_e6 / 1e6) + " " + Y(p.lat_e6 / 1e6); }).join("");
      return out + (river ? '<path d="' + river + '" fill="none" stroke="var(--sea)" stroke-width="2"/>' : "") + snap.forecast.places.map(function (p) {
        return '<circle cx="' + X(p.at[1]) + '" cy="' + Y(p.at[0]) + '" r="4" fill="var(--ink)"/><text x="' + X(p.at[1]) + '" y="' + (+Y(p.at[0]) - 8) + '" text-anchor="middle" class="pl">' + P.esc(p.name) + "</text>";
      }).join("");
    }

    function plot(t) {
      var pts = snap.reports.filter(function (r) { return r.position && r.state !== "answered"; });
      var c = here || snap.position, home = c;
      if (!c && pts.length) c = { lat_e6: pts.reduce(function (a, r) { return a + r.position.lat_e6; }, 0) / pts.length, lon_e6: pts.reduce(function (a, r) { return a + r.position.lon_e6; }, 0) / pts.length };
      var xy = pts.map(function (r) {
        return { r: r, x: (r.position.lon_e6 - c.lon_e6) * 0.11132 * Math.cos(c.lat_e6 / 1e6 * Math.PI / 180), y: (r.position.lat_e6 - c.lat_e6) * 0.11132 };
      });
      var far = xy.reduce(function (a, p) { return Math.max(a, Math.hypot(p.x, p.y)); }, 100), region = snap.forecast && c;
      if (region) snap.forecast.places.forEach(function (p) { far = Math.max(far, Math.hypot((p.at[1] * 1e6 - c.lon_e6) * 0.11132 * Math.cos(c.lat_e6 / 1e6 * Math.PI / 180), (p.at[0] * 1e6 - c.lat_e6) * 0.11132)); });
      var ring = [100, 200, 500, 1000, 2000, 5000, 10000, 20000, 50000].find(function (v) { return v * 3 >= far; }) || far / 3;
      var k = 58 / ring; view = c && { c: c, k: k };
      var label = function (m) { return m >= 1000 ? m / 1000 + " " + t.km : m + " " + t.m; };
      return '<svg class="plot" viewBox="0 0 400 400" role="img" aria-label="' + t.map + '">' + (region ? zones(c, k) : "") + [1, 2, 3].map(function (i) {
        return '<circle class="r" cx="200" cy="200" r="' + 58 * i + '"/><text x="204" y="' + (196 - 58 * i) + '">' + label(ring * i) + "</text>";
      }).join("") + '' + (home ? '<path d="M200 192l8 14h-16z" fill="var(--sea)"/>' : "") + '<text x="385" y="24" text-anchor="end">↑ ' + t.north + "</text>" + xy.map(function (p) {
        var hot = p.r.priority === "P1", me = open === p.r.id;
        return '<circle class="pin" data-open="' + p.r.id + '" cx="' + (200 + p.x * k).toFixed(1) + '" cy="' + (200 - p.y * k).toFixed(1) + '" r="' + (me ? 12 : hot ? 8 : 6) + '" fill="var(--' + (hot ? "fire" : "sea") + ')" stroke="var(--bg)" stroke-width="2"><title>' + w(p.r.need) + "</title></circle>";
      }).join("") + (snap.sensors && c ? snap.sensors.detections.map(function (d) {
        return (d.views || []).map(function (v) {
          // A line of sight, as far as the place, or to the edge if nobody knows it.
          var m = Math.cos(c.lat_e6 / 1e6 * Math.PI / 180), X = function (p) { return 200 + (p.lon_e6 - c.lon_e6) * 0.11132 * m * k; }, Y = function (p) { return 200 - (p.lat_e6 - c.lat_e6) * 0.11132 * k; };
          var x = X(v.from), y = Y(v.from), a = v.bearing * Math.PI / 180;
          return '<path d="M' + x.toFixed(1) + " " + y.toFixed(1) + "L" + (d.sighting ? X(d.centre).toFixed(1) + " " + Y(d.centre).toFixed(1) : (x + 600 * Math.sin(a)).toFixed(1) + " " + (y - 600 * Math.cos(a)).toFixed(1)) + '" stroke="var(--fire)" stroke-width="2" stroke-dasharray="6 5" fill="none"><title>' + P.esc(v.name) + "</title></path>";
        }).join("");
      }).join("") + snap.sensors.list.map(function (s) {
        var x = 200 + (s.position.lon_e6 - c.lon_e6) * 0.11132 * Math.cos(c.lat_e6 / 1e6 * Math.PI / 180) * k, y = 200 - (s.position.lat_e6 - c.lat_e6) * 0.11132 * k;
        if (x < 6 || y < 6 || x > 394 || y > 394) return "";
        return '<rect x="' + (x - 5).toFixed(1) + '" y="' + (y - 5).toFixed(1) + '" width="10" height="10" fill="' + (s.level === "warning" ? "var(--fire)" : "var(--bg)") + '" stroke="var(--' + (s.level === "warning" ? "fire" : "ink") + ')" stroke-width="2"><title>' + P.esc(s.name) + "</title></rect>";
      }).join("") : "") + "</svg>" + (snap.reports.some(function (r) { return !r.position; }) ? '<p class="small">' + snap.reports.filter(function (r) { return !r.position; }).length + " " + t.noplot + "</p>" : "");
    }
    // Pictures of what the cameras saw. They need the token, so an image tag cannot
    // fetch them by itself.
    function pictures() {
      var open = snap.sensors ? snap.sensors.detections.filter(function (d) { return d.views; }) : [];
      Object.keys(pics).forEach(function (id) {
        if (open.some(function (d) { return String(d.id) === id; })) return;
        if (pics[id].url) URL.revokeObjectURL(pics[id].url);
        delete pics[id];
      });
      open.forEach(function (d) {
        var p = pics[d.id];
        // Once more when another camera joins in.
        if (!api.picture || (p && (p.busy || p.views === d.views.length))) return;
        p = pics[d.id] = { busy: true, url: p && p.url, views: p ? p.views : 0 };
        api.picture(d.id).then(function (url) {
          if (p.url) URL.revokeObjectURL(p.url);
          p.url = url; p.views = d.views.length; p.busy = false; draw();
        }, function () { p.busy = false; });
      });
    }
    function row(r, t) {
      var bits = [r.people + " " + (r.need === "hazard" ? t.nsens : t.people)[+(r.people !== 1)]];
      if (r.injured) bits.push(r.injured + " " + t.injured[+(r.injured !== 1)]);
      if (r.battery != null) bits.push(t.at + " " + r.battery + "%");
      if (r.source === "voice_call") bits.push(t.voice);
      if (!r.position) bits.push(t.nopos);
      if (r.doubtful) bits.push(t.doubt);
      if (r.group) bits.push(t.group);
      return '<li><button type="button" class="rep" data-open="' + r.id + '" aria-expanded="' + (open === r.id) + '"><span class="tag ' + r.priority + '">' + r.priority + '</span><span class="what">' + w(r.need) + '</span><span class="st ' + r.state + '">' + w(r.state) + '</span><span class="meta">' + P.clock(r.received) + " · " + bits.join(" · ") + (r.text ? "<br>" + P.esc(r.text) : "") + (r.answered_by ? "<br>" + t.by + " " + P.esc(r.answered_by) + (r.note ? ": " + P.esc(r.note) : "") : "") + "</span></button>" +
        (open === r.id && r.state !== "answered" ? '<form data-id="' + r.id + '"><label>' + t.note + '<input id="note" name="note" maxlength="160" autocomplete="off"></label><button class="go">' + t.go + "</button>" + (r.need === "fire" && r.position && snap.forecast ? '<button type="button" data-do="from" data-id="' + r.id + '">' + t.from + "</button>" : "") + "</form>" : "") + "</li>";
    }
    function draw() {
      var t = T[lang];
      root.lang = lang;
      root.querySelectorAll("[data-t]").forEach(function (e) { e.textContent = t[e.dataset.t]; });
      root.querySelector("[data-do=lang]").textContent = t.other;
      put("err", (snap && snap.training ? "<b>" + t.drill + "</b><br>" : "") + (snap && snap.clock_lost ? "<b>" + t.clock + "</b><br>" : "") + (lost ? t.lost : P.esc(error)));
      if (!snap) return;
      root.firstChild.classList.toggle("desk", !!snap.desk);
      if (snap.desk) root.querySelector('[data-t=map]').textContent = t.mapDesk;
      put("name", P.esc(snap.unit) + "<small>" + P.esc(snap.operator) + "</small>");
      if (!snap.desk) {
        put("gauges", [[t.mode, w(snap.mode)], [t.bat, snap.battery + "%"], [t.queue, snap.queued], [t.air, Math.round(snap.airtime * 100) + "%"]].concat(snap.vhf != null ? [[t.vhf, Math.round(snap.vhf * 100) + "%"]] : []).map(function (g) { return "<div>" + g[0] + "<b>" + g[1] + "</b></div>"; }).join(""));
        put("air", snap.on_air.map(function (a) { return '<div class="air"><b>' + a.message_identifier + "</b> " + P.esc(a[lang]) + "</div>"; }).join("") || "<p>" + t.noair + "</p>");
        put("links", snap.links.map(function (l) { return '<button type="button" data-link="' + l.link + '" aria-pressed="' + l.up + '">' + w(l.link) + (l.detail || l.rtt_ms != null ? "<small>" + P.esc([l.detail, l.rtt_ms != null ? l.rtt_ms + " ms" : ""].filter(Boolean).join(" · ")) + "</small>" : "") + "</button>"; }).join("") + (snap.links.some(function (l) { return l.manual; }) ? '<button type="button" data-do="auto">' + t.auto + "</button>" : ""));
        var sn = snap.sensors, sb = root.querySelector("[data-r=sensors]");
        sb.hidden = !sn;
        put("alarms", sn ? sn.detections.map(function (d) {
          var f = foresee(d.id) || d, at = (f.centre.lat_e6 / 1e6).toFixed(4) + "," + (f.centre.lon_e6 / 1e6).toFixed(4), views = d.views || [], lost = views.length && !d.sighting && d.sensors.length === views.length;
          return '<div class="alarm' + (d.confirmed ? " sure" : "") + '"><b>' + w(d.hazard === "other" ? "hazard" : d.hazard) + "</b> · " + P.clock(d.since) + "<br>" + P.esc(d.sensors.join(", ")) + ". " + (d.confirmed ? t.two : views.length ? t.eye : d.sighting ? t.told : t.one) +
            (views.length ? "<p>" + t.way + ": " + views.map(function (v) { return P.esc(v.name) + " <b>" + Math.round(v.bearing) + "°</b>"; }).join(" · ") + "</p>" + (pics[d.id] && pics[d.id].url ? '<img class="seen" src="' + pics[d.id].url + '" alt="' + t.pic + '">' : "") : "") +
            (lost ? "<p>" + t.nowhere + "</p>" : risks(d, t) + "<span>" + t.sugg + ":</span> <code>phryktoria sign --key … --key … --hazard " + d.hazard + " --severity " + d.severity + " --at " + at + " --radius " + f.radius_m + " --code " + d.code + "</code><small>" + t.notme + "</small>") + (d.sighting || views.length ? '<button type="button" data-do="shut" data-id="' + d.id + '">' + (views.length ? t.wrong : t.shut) + "</button>" : "") + "</div>";
        }).join("") : "");
        if (sn) {
          var rank = { warning: 0, watch: 1, normal: 2 };
          put("sensors", (sn.list.length ? "<h2>" + t.sens + "</h2>" : "") + '<ul class="keys sensors">' + sn.list.slice().sort(function (a, b) { return rank[a.level] - rank[b.level] || b.silent - a.silent; }).map(function (s) {
            var v = Object.keys(s.values).map(function (k) { return Math.round(s.values[k].value * 100) / 100 + " " + s.values[k].unit; }).join(" · ");
            return '<li><span>' + P.esc(s.name) + "<small>" + w(s.hazard === "other" ? "hazard" : s.hazard) + (s.battery != null ? " · " + t.at + " " + s.battery + "%" : "") + '</small></span><span class="lv ' + (s.silent ? "watch" : s.level) + '">' + (s.heard == null ? t.never : s.silent ? t.quiet : t.lvl[s.level]) + "</span><span>" + P.esc(v) + "</span></li>";
          }).join("") + "</ul>" + ((sn.cameras || []).length ? "<h2>" + t.cams + '</h2><ul class="keys sensors">' + sn.cameras.map(function (c) {
            return "<li><span>" + P.esc(c.name) + "<small>" + t.sees[c.kind] + (c.fault ? " · " + P.esc(c.fault) : "") + '</small></span><span class="lv ' + (c.fault ? "watch" : "") + '">' + (c.fault ? t.quiet : c.heard == null ? t.never : t.works) + "</span><span>" + (c.heard ? P.clock(c.heard) : "") + "</span></li>";
          }).join("") + "</ul>" : ""));
        }
        var en = snap.power, eb = root.querySelector("[data-r=energy]");
        if (eb) eb.hidden = !en;
        if (en && eb) {
          var W = function (v) { return v == null ? "–" : Math.round(v) + " W"; };
          var line = function (name, note, s, part) {
            return "<li><span>" + P.esc(name) + "<small>" + note + (s.fault ? ' · <span class="err">' + P.esc(s.fault) + "</span>" : "") + '</small></span><span class="lv ' + (s.on ? "" : "watch") + '">' + t.choice[s.on ? "on" : "off"] + "</span>" +
              (part === undefined ? "<span></span>" : '<span class="pick">' + ["auto", "on", "off"].map(function (c) { return '<button type="button" data-do="power" data-choice="' + c + '" data-part="' + P.esc(part === null ? "" : part) + '" aria-pressed="' + (s.choice === c) + '">' + t.choice[c] + "</button>"; }).join("") + "</span>") + "</li>";
          };
          put("energy", "<h2>" + t.energy + "</h2>" + (en.charge == null ? '<p class="err" role="status">' + t.blind + "</p>" : "<p><b>" + t.bat + " " + en.charge + "%</b>" + (en.battery_w == null ? "" : " · " + t[en.battery_w < 0 ? "outof" : "into"] + " " + W(Math.abs(en.battery_w))) + (en.solar_w == null ? "" : " · " + t.sun + " " + W(en.solar_w)) + " · " + t.use + " " + W(en.use_w) + (en.hours == null ? "" : "<br>" + t.left + ": <b>" + (en.hours < 10 ? en.hours.toFixed(1).replace(".", t.hours === "ώρες" ? "," : ".") : Math.round(en.hours)) + " " + t.hours + "</b>") + "</p>") +
            '<ul class="keys sensors">' + en.loads.map(function (l) { return line(l.name, Math.round(l.watts) + " W · " + (l.off_below == null ? t.stays : t.below + " " + l.off_below + "%"), l.state, l.fixed ? undefined : l.name); }).join("") +
            (en.generator ? line(t.gen, en.generator.automatic ? t.genAuto + " " + en.generator.start_below + "%" : t.genHand, en.generator.state, null) : "") + "</ul>");
        }
        var c5 = snap.cell5g, box = root.querySelector("[data-r=cell]");
        box.hidden = !c5;
        if (c5) {
          var is = !c5.wanted ? (c5.on_air ? "stopping" : "off") : snap.mode === "low_power" ? "low" : c5.on_air ? "on" : "starting";
          put("cell", "<h2>" + t.cell + '</h2><p role="status">' + t.cellIs[is] + (is === "on" ? " · " + c5.phones + " " + t.phones[+(c5.phones !== 1)] : "") + (c5.fault ? '<br><span class="err">' + P.esc(c5.fault) + "</span>" : "") + '</p><button type="button" data-do="cell">' + t.cellGo[+c5.wanted] + "</button>");
        }
        put("keys", '<ul class="keys">' + snap.keys.map(function (k) { return "<li><span>" + P.esc(k.holder) + "</span><span>" + t.role[k.role] + "</span><code>" + k.id + "</code></li>"; }).join("") + "</ul>");
        put("said", said);
        root.querySelector("#order").placeholder = t.orderHint;
        root.querySelector("#order").setAttribute("aria-label", t.order);
      }
      put("plot", plot(t));
      put("mark", snap.forecast ? '<button type="button" data-do="aim" aria-pressed="' + aim + '">' + t.seen[+aim] + "</button>" : "");
      // Do not redraw the list while someone is typing an answer in it.
      var f = root.querySelector("form[data-id]");
      if (!(f && f.contains(document.activeElement)) || last.open !== open) {
        last.open = open;
        put("list", snap.reports.length ? '<ul class="list">' + snap.reports.map(function (r) { return row(r, t); }).join("") + "</ul>" : "<p>" + t.none + "</p>");
      }
    }
    function refresh() {
      if (busy) return;
      busy = true;
      api.snapshot().then(function (s) { snap = s; lost = false; pictures(); }, function (e) { busy = false; if (e.status === 401 && opt.onDenied) { opt.onDenied(); return "gone"; } lost = true; }).then(function (r) { busy = false; if (r !== "gone") draw(); });
    }
    function act(p) { error = ""; p.then(refresh, function (e) { error = e.message; draw(); }); }

    root.addEventListener("click", function (e) {
      var map = aim && e.target.closest(".plot");
      if (map) {
        // From the picture back to latitude and longitude.
        var q = map.getBoundingClientRect(), x = (e.clientX - q.left) / q.width * 400 - 200, y = 200 - (e.clientY - q.top) / q.height * 400, c = view.c;
        aim = false;
        act(api.fire((c.lat_e6 + y / view.k / 0.11132) / 1e6, (c.lon_e6 + x / view.k / 0.11132 / Math.cos(c.lat_e6 / 1e6 * Math.PI / 180)) / 1e6, 0));
        return;
      }
      var b = e.target.closest("[data-open],[data-link],[data-do]");
      if (!b) return;
      if (b.dataset.do === "lang") { lang = lang === "el" ? "en" : "el"; last.open = {}; draw(); }
      else if (b.dataset.do === "auto") act(Promise.all(snap.links.filter(function (l) { return l.manual; }).map(function (l) { return api.link(l.link, null); })));
      else if (b.dataset.do === "aim") { aim = !aim; draw(); }
      else if (b.dataset.do === "shut") act(api.shut(b.dataset.id));
      else if (b.dataset.do === "from") {
        var from = snap.reports.find(function (r) { return r.id === b.dataset.id; });
        act(api.fire(from.position.lat_e6 / 1e6, from.position.lon_e6 / 1e6, Math.max(0, Math.round((snap.now - from.received) / 60))));
      }
      else if (b.dataset.do === "power") act(api.power(b.dataset.part || null, b.dataset.choice));
      else if (b.dataset.do === "cell") act(api.cell(!snap.cell5g.wanted));
      else if (b.dataset.link) act(api.link(b.dataset.link, b.getAttribute("aria-pressed") !== "true"));
      else {
        open = open === b.dataset.open ? null : b.dataset.open;
        draw();
        var again = root.querySelector('button[data-open="' + open + '"]');
        if (again && b.tagName !== "BUTTON") again.scrollIntoView({ block: "nearest" });
        if (again) again.focus({ preventScroll: true });
      }
    });
    root.addEventListener("submit", function (e) {
      e.preventDefault();
      var f = e.target;
      if (f.hasAttribute("data-order")) {
        said = "";
        act(api.order(f.elements.order.value.trim()).then(function (r) { said = T[lang].done[r.outcome] || ""; f.reset(); }));
        return;
      }
      open = null;
      act(api.answer(f.dataset.id, f.elements.note.value));
    });
    draw();
    refresh();
    var timer = setInterval(refresh, opt.every || 2000);
    return { stop: function () { clearInterval(timer); }, refresh: refresh };
  };
})();
// Start only on the unit's own page. The token stays in memory for this tab.
if (document.currentScript && document.currentScript.hasAttribute("data-start")) {
  (function () {
    var app = document.getElementById("app"), view = null;
    function login(msg) {
      if (view) view.stop();
      view = null;
      var box = document.createElement("div");
      app.replaceChildren(box);
      box.innerHTML = '<form class="login"><h1>Phryktoria</h1><p class="err" role="alert">' + msg + '</p><label>Κωδικός χειριστή / Operator token<input id="token" type="password" name="token" required autocomplete="current-password"></label><button>Σύνδεση / Sign in</button></form>';
      box.onsubmit = function (e) {
        e.preventDefault();
        var token = e.target.elements.token.value.trim();
        function call(m, u, b) { return PH.call(m, u, b, token); }
        PH.call("GET", "/api/snapshot", null, token).then(function () {
          var root = document.createElement("div");
          app.replaceChildren(root);
          view = window.mountConsole(root, {
            snapshot: function () { return call("GET", "/api/snapshot"); },
            answer: function (id, note) { return call("POST", "/api/reports/" + id + "/answer", { note: note }); },
            order: function (hex) { return call("POST", "/api/orders", { hex: hex }); },
            link: function (l, up) { return call("POST", "/api/links", { link: l, up: up }); },
            fire: function (lat, lon, ago) { return call("POST", "/api/fires", { lat: lat, lon: lon, minutes_ago: ago }); },
            shut: function (id) { return call("POST", "/api/fires/" + id + "/close", {}); },
            picture: function (id) { return PH.call("GET", "/api/fires/" + id + "/picture", null, token, "blob").then(URL.createObjectURL); },
            power: function (part, choice) { return call("POST", "/api/power", { part: part, choice: choice }); },
            cell: function (on) { return call("POST", "/api/cell5g", { on: on }); }
          }, { onDenied: function () { login("Λήξη σύνδεσης / Signed out"); } });
        }, function (err) { login(err.status === 401 ? "Λάθος κωδικός / Wrong token" : "Η μονάδα δεν απαντά / The unit does not answer"); });
      };
    }
    login("");
  })();
}
