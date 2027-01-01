// The help page a person sees after joining the unit's Wi-Fi.
(function () {
  "use strict";
  var P = window.PH;
  var T = {
    el: { other: "English", title: "Χρειάζεστε βοήθεια;", mine: "Η αναφορά σας", lead: "Στείλτε αναφορά στο 112 μέσω αυτής της μονάδας.", what: "Τι συμβαίνει;", people: "Πόσα άτομα;", injured: "Τραυματίες", where: "Πού είστε; Τι βλέπετε;",
      hint: "Οδός, όροφος, χωριό ή κάτι που ξεχωρίζει", send: "Αποστολή αναφοράς", sending: "Αποστολή…", pick: "Επιλέξτε τι συμβαίνει", retry: "Δεν στάλθηκε ακόμη. Μείνετε κοντά στη μονάδα, προσπαθούμε ξανά μόνοι μας.",
      s1: "Την έλαβε η μονάδα", s1b: "Η αναφορά αποθηκεύτηκε.", s2: "Έφτασε στο 112", s2w: "Θα σταλεί μόλις υπάρξει σύνδεση.", s2b: "Το 112 έχει την αναφορά σας.", s3: "Απάντησε άνθρωπος", s3w: "Δεν υπάρχει ακόμη απάντηση.",
      stay: "Αν κινδυνεύετε εκεί που είστε, απομακρυνθείτε. Μην περιμένετε απάντηση.", again: "Νέα αναφορά", call: "Αν το τηλέφωνό σας έχει σήμα, καλέστε το 112.", pos: "Προστέθηκε η θέση του τηλεφώνου σας.", less: "Λιγότερα", more: "Περισσότερα" },
    en: { other: "Ελληνικά", title: "Do you need help?", mine: "Your report", lead: "Send a report to 112 through this unit.", what: "What is happening?", people: "How many people?", injured: "Injured", where: "Where are you? What do you see?",
      hint: "Street, floor, village or a landmark", send: "Send report", sending: "Sending…", pick: "Choose what is happening", retry: "Not sent yet. Stay near the unit, the page keeps trying.",
      s1: "Received by the unit", s1b: "Your report is saved.", s2: "Reached 112", s2w: "It goes out as soon as there is a connection.", s2b: "112 has your report.", s3: "A person answered", s3w: "No answer yet.",
      stay: "If you are in danger where you are, move away. Do not wait for an answer.", again: "New report", call: "If your phone has signal, call 112.", pos: "Your phone's position was added.", less: "Fewer", more: "More" }
  };
  var icon = {
    medical: "M12 5v14M5 12h14", trapped: "M3 20h18M5 20V9l7-5 7 5v11M9 20l3-6 3 6", fire: "M12 3c1 4 6 6 6 11a6 6 0 0 1-12 0c0-2 1-3 2-4 1 2 2 2 2 2 0-4 2-6 2-9z",
    water: "M12 3s6 7 6 11a6 6 0 0 1-12 0c0-4 6-11 6-11z", other: "M12 17h.01M9 9a3 3 0 1 1 4 3c-1 .5-1 1-1 2M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z", safe: "M5 13l4 4L19 7"
  };

  window.mountSOS = function (root, api, opt) {
    opt = opt || {};
    var key = opt.key === undefined ? "phryktoria" : opt.key; // null keeps nothing
    var saved = (key && P.load(key)) || {};
    var s = { lang: opt.lang || saved.lang || (/^el/i.test(navigator.language || "") ? "el" : "en"), need: null, people: 1, injured: 0, text: "", pos: null, acc: 0, bat: null, sent: saved.sent || null, state: null, trying: false, failed: false, alerts: [] };
    var timer = null, dead = false;

    function keep() { if (key) P.save(key, { lang: s.lang, sent: s.sent }); }
    function el(id) { return root.querySelector("[data-id=" + id + "]"); }
    function alerts() {
      return s.alerts.map(function (a) {
        return '<section class="alert"><b>' + P.esc(P.word(s.lang, a.alert.hazard)) + "</b><span>" + P.esc([a[s.lang], a.alert.text].filter(Boolean).join(" ")) + "</span></section>";
      }).join("");
    }
    function count(id, label) {
      var t = T[s.lang];
      return "<div><span>" + label + '</span><div class="count"><button type="button" data-less="' + id + '" aria-label="' + label + ": " + t.less + '">−</button><output data-id="' + id + '" aria-live="polite">' + s[id] +
        '</output><button type="button" data-more="' + id + '" aria-label="' + label + ": " + t.more + '">+</button></div></div>';
    }
    function form() {
      var t = T[s.lang];
      return '<div><h2 id="w">' + t.what + '</h2><div class="needs" role="group" aria-labelledby="w">' + P.needs.map(function (n) {
        return '<button type="button" data-need="' + n + '" aria-pressed="' + (s.need === n) + '"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="' + icon[n] + '"/></svg>' + P.word(s.lang, n) + "</button>";
      }).join("") + '</div></div><div class="row">' + count("people", t.people) + count("injured", t.injured) + "</div>" +
        '<label><h2>' + t.where + '</h2><textarea id="sos-text" data-id="text" rows="2" maxlength="80" placeholder="' + t.hint + '">' + P.esc(s.text) + "</textarea></label>" +
        (s.pos ? '<p class="small">' + t.pos + "</p>" : "") +
        '<button type="button" class="send" data-id="send"' + (s.need ? "" : " disabled") + ">" + (s.need ? t.send : t.pick) + '</button><p class="small">' + t.call + "</p>";
    }
    function progress() {
      var t = T[s.lang], st = s.state, d = st && st.delivered, a = st && st.answered;
      function step(done, title, text) { return '<li class="' + (done ? "done" : "") + '"><span><b>' + title + "</b>" + text + "</span></li>"; }
      return (st ? "" : '<p class="note" role="status">' + (s.failed ? t.retry : t.sending) + "</p>") +
        '<ol class="steps" aria-live="polite">' + step(st, t.s1, st ? t.s1b + " " + P.clock(st.received) : "") + step(d, t.s2, d ? t.s2b + " " + P.clock(d) : t.s2w) +
        step(a, t.s3, a ? P.esc(st.note || "") + " " + P.clock(a) : t.s3w) + '</ol><p class="note">' + t.stay + "</p>" +
        (st ? '<button type="button" data-id="again">' + t.again + "</button>" : "");
    }
    function draw() {
      var t = T[s.lang];
      root.lang = s.lang;
      root.innerHTML = '<div class="sos"><header><div class="bar"><span>112</span><button type="button" data-id="lang" lang="' + (s.lang === "el" ? "en" : "el") + '">' + t.other + "</button></div><h1>" + (s.sent ? t.mine : t.title) + "</h1>" + (s.sent ? "" : "<p>" + t.lead + "</p>") + '</header><main><div data-id="alerts">' + alerts() + "</div>" + (s.sent ? progress() : form()) + "</main></div>";
    }

    function push() {
      if (s.trying || !s.sent || s.state) return;
      s.trying = true;
      api.sos(s.sent).then(function (r) { s.state = r; s.failed = false; }, function () { s.failed = true; }).then(function () { s.trying = false; if (!dead && s.sent) draw(); });
    }
    function poll() {
      api.status().then(function (r) {
        var changed = JSON.stringify(r.alerts) !== JSON.stringify(s.alerts);
        s.alerts = r.alerts;
        if (changed && el("alerts")) el("alerts").innerHTML = alerts();
      }, function () {});
      if (s.sent && !s.state) push();
      else if (s.sent && !s.state.answered) {
        api.state(s.sent.id).then(function (r) {
          if (s.sent && JSON.stringify(r) !== JSON.stringify(s.state)) { s.state = r; draw(); }
        }, function (e) { if (e.status === 404) { s.state = null; push(); } }); // the unit was replaced: send again
      }
    }

    root.addEventListener("input", function (e) { if (e.target.dataset.id === "text") s.text = e.target.value; });
    root.addEventListener("click", function (e) {
      var b = e.target.closest("button");
      if (!b || !root.contains(b)) return;
      var d = b.dataset, n;
      if (d.need) {
        s.need = d.need;
        root.querySelectorAll("[data-need]").forEach(function (x) { x.setAttribute("aria-pressed", x === b); });
        el("send").disabled = false;
        el("send").textContent = T[s.lang].send;
      } else if ((n = d.less || d.more)) {
        s[n] = Math.max(n === "people" ? 1 : 0, Math.min(99, s[n] + (d.more ? 1 : -1)));
        if (n === "injured") s.people = Math.max(s.people, s.injured); else s.injured = Math.min(s.injured, s.people);
        el("people").textContent = s.people;
        el("injured").textContent = s.injured;
      } else if (d.id === "lang") { s.lang = s.lang === "el" ? "en" : "el"; keep(); draw(); }
      else if (d.id === "again") { s.sent = s.state = s.need = null; s.text = ""; s.people = 1; s.injured = 0; keep(); draw(); }
      else if (d.id === "send" && s.need) {
        // The id is fixed before the first try, so a retry can never file twice.
        s.sent = { id: P.id(), need: s.need, people: s.people, injured: s.injured, text: s.text, at: Math.floor(Date.now() / 1000), position: s.pos, accuracy_m: s.acc, battery: s.bat };
        keep(); draw(); push();
      }
    });

    // Browsers give a position only to secure pages, so it is a bonus here.
    if (opt.sense !== false && window.isSecureContext && navigator.geolocation) {
      navigator.geolocation.getCurrentPosition(function (p) {
        s.pos = { lat_e6: Math.round(p.coords.latitude * 1e6), lon_e6: Math.round(p.coords.longitude * 1e6) };
        s.acc = Math.min(65535, Math.round(p.coords.accuracy));
        if (!s.sent) draw();
      }, function () {}, { enableHighAccuracy: true, timeout: 30000 });
    }
    if (opt.sense !== false && navigator.getBattery) navigator.getBattery().then(function (b) { s.bat = Math.round(b.level * 100); }, function () {});
    draw();
    poll();
    timer = setInterval(poll, opt.every || 4000);
    return { stop: function () { dead = true; clearInterval(timer); } };
  };
})();
// Start only on the unit's own page; the demo and tests mount it themselves.
if (document.currentScript && document.currentScript.hasAttribute("data-start")) {
  window.mountSOS(document.getElementById("app"), {
    status: function () { return PH.call("GET", "/api/status"); },
    sos: function (r) { return PH.call("POST", "/api/sos", r); },
    state: function (id) { return PH.call("GET", "/api/sos/" + id); }
  });
}
