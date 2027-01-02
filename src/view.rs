//! What the two screens show: the unit's console and the 112 desk.

use crate::{
    centre::Centre,
    clock_is_lost,
    node::Node,
    store::{Result, Store},
    wire::hex,
    Time,
};
use serde_json::{json, Value};

pub fn totals(store: &Store) -> Result<Vec<Value>> {
    let t = store.totals()?;
    Ok(t.into_iter()
        .map(|(need, open, all)| json!({ "need": need, "open": open, "all": all }))
        .collect())
}

pub fn unit(n: &mut Node, operator: &str, now: Time) -> Result<Value> {
    let mode = n.mode();
    let airtime = n.airtime_share(now);
    let mut keys: Vec<Value> = n
        .ring()
        .list()
        .map(|(id, k)| json!({ "id": hex(&id), "holder": k.holder, "role": k.role }))
        .collect();
    keys.sort_by_key(ToString::to_string);
    let s = &n.sensors;
    let used = !(s.is_empty() && s.detections().is_empty() && s.cameras.is_empty());
    let sensors = used.then(|| n.sensors.view(now));
    let vhf = n.vhf_share(now);
    let forecast = n.forecaster.as_ref().map(|f| {
        let (g, river) = (&f.region().grid, f.region().river.as_ref());
        let course = river.map(|r| {
            r.reaches
                .iter()
                .map(|x| g.position(x.at))
                .collect::<Vec<_>>()
        });
        json!({ "region": f.region().name, "grid": g, "places": f.region().places, "river": course,
            "wind": f.wind_now(), "list": f.all() })
    });
    Ok(json!({
        "unit": n.cfg.name, "operator": operator, "position": n.cfg.position, "now": now, "clock_lost": clock_is_lost(now), "mode": mode,
        "battery": n.battery, "battery_manual": n.battery_manual, "lte_ok": n.lte_ok,
        "power": n.power.as_ref().map(|p| p.view(now)), "links": n.links.states(), "cell5g": n.cell5g, "sensors": sensors, "forecast": forecast,
        "training": n.training, "airtime": airtime, "vhf": vhf, "queued": n.store().queued()?,
        "on_air": n.on_air(), "alerts": n.live_alerts(now)?, "keys": keys,
        "reports": n.store().reports(500)?, "totals": totals(n.store())?,
    }))
}

pub fn desk(c: &Centre, operator: &str, now: Time) -> Result<Value> {
    Ok(
        json!({ "desk": true, "operator": operator, "unit": "112", "now": now,
        "reports": c.store().reports(1000)?, "totals": totals(c.store())? }),
    )
}
