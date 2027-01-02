// Shared words and helpers. Plain script: it must run on old phones.
(function () {
  "use strict";
  var words = {
    el: {
      medical: "Τραυματίας ή ασθενής", trapped: "Εγκλωβισμός", fire: "Φωτιά", water: "Νερό ή τροφή", other: "Άλλη βοήθεια", safe: "Είμαι ασφαλής", hazard: "Συναγερμός αισθητήρων",
      wildfire: "Δασική πυρκαγιά", earthquake: "Σεισμός", flood: "Πλημμύρα", storm: "Καταιγίδα", industrial: "Βιομηχανικό ατύχημα", radiation: "Ραδιενέργεια",
      connected: "Συνδεδεμένη", isolated: "Αυτόνομη", low_power: "Χαμηλή ισχύς", relay: "Αναμετάδοση",
      terrestrial: "Οπτική ίνα", cellular: "Κινητό 5G", satellite_broadband: "Starlink", satellite_messaging: "Δορυφορικά μηνύματα", vhf_uhf: "Ασύρματος VHF/UHF", mesh: "Δίκτυο LoRa",
      received: "Στη μονάδα", delivered: "Στο 112", answered: "Απαντήθηκε"
    },
    en: {
      medical: "Injured or ill", trapped: "Trapped", fire: "Fire", water: "Water or food", other: "Other help", safe: "I am safe", hazard: "Sensor alarm",
      wildfire: "Wildfire", earthquake: "Earthquake", flood: "Flood", storm: "Storm", industrial: "Industrial accident", radiation: "Radiation",
      connected: "Connected", isolated: "Isolated", low_power: "Low power", relay: "Relay",
      terrestrial: "Fibre", cellular: "5G modem", satellite_broadband: "Starlink", satellite_messaging: "Satellite messaging", vhf_uhf: "VHF/UHF radio", mesh: "LoRa mesh",
      received: "On the unit", delivered: "At 112", answered: "Answered"
    }
  };
  window.PH = {
    needs: ["medical", "trapped", "fire", "water", "other", "safe"],
    word: function (lang, key) { return words[lang][key] || key; },
    esc: function (s) {
      return String(s == null ? "" : s).replace(/[&<>"']/g, function (c) { return "&#" + c.charCodeAt(0) + ";"; });
    },
    clock: function (t) {
      var d = new Date(t * 1000);
      return ("0" + d.getHours()).slice(-2) + ":" + ("0" + d.getMinutes()).slice(-2);
    },
    id: function () {
      var b = new Uint8Array(16), s = "";
      crypto.getRandomValues(b);
      for (var i = 0; i < 16; i++) s += ("0" + b[i].toString(16)).slice(-2);
      return s;
    },
    save: function (k, v) { try { v === null ? localStorage.removeItem(k) : localStorage.setItem(k, JSON.stringify(v)); } catch (e) { /* private mode */ } },
    load: function (k) { try { return JSON.parse(localStorage.getItem(k)); } catch (e) { return null; } },
    // Always settles, and never waits longer than `ms`: radio links stall.
    call: function (method, url, body, token, kind) {
      return new Promise(function (ok, no) {
        var x = new XMLHttpRequest();
        x.open(method, url);
        x.timeout = 10000;
        if (kind) x.responseType = kind;
        if (body) x.setRequestHeader("content-type", "application/json");
        if (token) x.setRequestHeader("authorization", "Bearer " + token);
        x.onload = function () {
          var r = kind ? x.response : {};
          try { if (!kind) r = JSON.parse(x.responseText); } catch (e) { /* not JSON */ }
          if (x.status >= 200 && x.status < 300) ok(r); else { var err = new Error(r.error || "HTTP " + x.status); err.status = x.status; no(err); }
        };
        x.onerror = x.ontimeout = function () { no(new Error("offline")); };
        x.send(body ? JSON.stringify(body) : null);
      });
    }
  };
})();
