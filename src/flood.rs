//! Rain to river to flooded ground, for short steep rivers.
//!
//! Losses follow the SCS curve number, runoff the SCS unit hydrograph with the
//! Kirpich time of concentration, routing is Muskingum-Cunge, and depth comes
//! from Manning's formula for a channel with a flood plain.

use crate::region::{Inflow, Reach, River};

/// Flow in a channel with a flood plain on its sides, at a given depth.
pub fn flow(r: &Reach, rough: [f64; 2], depth: f64) -> f64 {
    let d = depth.max(0.0);
    // Wide-channel form: the wetted edge is about the width.
    let part = |width: f64, d: f64, n: f64| width * d.powf(5.0 / 3.0) * r.slope.sqrt() / n;
    part(r.width, d, rough[0]) + part(r.plain, (d - r.bank).max(0.0), rough[1])
}
/// Wet area across the flow at a given depth.
pub fn area(r: &Reach, depth: f64) -> f64 {
    r.width * depth.max(0.0) + r.plain * (depth - r.bank).max(0.0)
}
/// Depth at which `f`, which grows with depth, equals `value`.
fn depth_where(f: impl Fn(f64) -> f64, value: f64) -> f64 {
    let (mut lo, mut hi) = (0.0, 40.0);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if f(mid) < value {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.0
}
pub fn depth(r: &Reach, rough: [f64; 2], flow_m3s: f64) -> f64 {
    depth_where(|d| flow(r, rough, d), flow_m3s)
}

/// Kirpich: minutes of travel from the farthest point of a catchment.
pub fn concentration_min(i: &Inflow) -> f64 {
    let slope = (i.drop_m / i.length_m).max(0.0005);
    0.01947 * i.length_m.powf(0.77) * slope.powf(-0.385)
}

/// Rain that runs off, in total mm, from total rain in mm.
pub fn runoff_mm(rain: f64, curve: f64) -> f64 {
    let hold = 25_400.0 / curve - 254.0;
    let past = (rain - 0.2 * hold).max(0.0);
    past * past / (past + hold)
}

/// Share of the runoff that arrives in each step: the SCS curvilinear unit
/// hydrograph, written as a gamma curve. Shares add up to one.
pub fn unit_hydrograph(peak_s: f64, step_s: f64) -> Vec<f64> {
    const SHAPE: f64 = 3.7;
    let n = (5.0 * peak_s / step_s).ceil().max(1.0) as usize;
    let mut u: Vec<f64> = (0..n)
        .map(|i| {
            let x = (i as f64 + 0.5) * step_s / peak_s;
            (x * (1.0 - x).exp()).powf(SHAPE)
        })
        .collect();
    let sum: f64 = u.iter().sum();
    u.iter_mut().for_each(|v| *v /= sum);
    u
}

/// Flow from one catchment in m3/s at each step, for rain in mm/h at each step.
pub fn hydrograph(i: &Inflow, rain: &[f64], step_s: f64, curve: f64, slower: f64) -> Vec<f64> {
    let peak = (0.6 * concentration_min(i) * 60.0 * slower + step_s / 2.0).max(step_s);
    let unit = unit_hydrograph(peak, step_s);
    let (mut total, mut before) = (0.0, 0.0);
    let mut out = vec![0.0; rain.len()];
    for (k, mm_h) in rain.iter().enumerate() {
        total += mm_h * step_s / 3600.0;
        let run = runoff_mm(total, curve);
        let mm = run - before;
        before = run;
        if mm > 0.0 {
            let m3s = mm * 1e-3 * i.area_km2 * 1e6 / step_s;
            for (o, u) in out[k..].iter_mut().zip(&unit) {
                *o += m3s * u;
            }
        }
    }
    out
}

/// Route flows down the river. `joins[i]` holds the flow that enters at reach
/// `i`. Returns the flow leaving each reach at each step.
pub fn route(
    river: &River,
    joins: &[(usize, Vec<f64>)],
    step_s: f64,
    rough: [f64; 2],
) -> Vec<Vec<f64>> {
    let steps = joins.iter().map(|j| j.1.len()).max().unwrap_or(0);
    let mut flow_in = vec![0.0; steps];
    let mut out = Vec::with_capacity(river.reaches.len());
    for (i, reach) in river.reaches.iter().enumerate() {
        for (_, q) in joins.iter().filter(|j| j.0 == i) {
            for (a, b) in flow_in.iter_mut().zip(q) {
                *a += b;
            }
        }
        let typical = 0.6 * flow_in.iter().copied().fold(0.0, f64::max).max(0.1);
        let d = depth(reach, rough, typical);
        // Speed of a flood wave: how flow changes with wet area.
        let (a, b) = (d * 0.95, d * 1.05);
        let wave =
            (flow(reach, rough, b) - flow(reach, rough, a)) / (area(reach, b) - area(reach, a));
        let wide = reach.width + if d > reach.bank { reach.plain } else { 0.0 };
        let k = river.reach_m / wave;
        let x =
            (0.5 * (1.0 - typical / (wide * reach.slope * wave * river.reach_m))).clamp(0.0, 0.5);
        let fine = (2.0 * k * (1.0 - x)).max(1.0);
        let parts = (step_s / fine).ceil().max(1.0) as usize;
        let dt = step_s / parts as f64;
        // With this limit no coefficient is negative, so flow never is either.
        let x = x.min(dt / (2.0 * k));
        let all = k * (1.0 - x) + dt / 2.0;
        let c0 = (dt / 2.0 - k * x) / all;
        let c1 = (dt / 2.0 + k * x) / all;
        let c2 = (k * (1.0 - x) - dt / 2.0) / all;
        let mut q = 0.0;
        let mut before = 0.0;
        let mut leaving = Vec::with_capacity(steps);
        for &end in &flow_in {
            let start = before;
            for p in 1..=parts {
                let now = start + (end - start) * p as f64 / parts as f64;
                q = c0 * now + c1 * before + c2 * q;
                before = now;
            }
            leaving.push(q);
        }
        flow_in.clone_from(&leaving);
        out.push(leaving);
    }
    out
}

/// The flood that "really" happens in a drill. It solves the kinematic wave in
/// small steps and has uneven catchments, unlike the forecast.
pub struct Torrent {
    pub depth: Vec<f64>,
    wet: Vec<f64>,
    /// Per inflow: total rain, runoff so far, and three storage tanks in m3.
    basins: Vec<(f64, f64, [f64; 3])>,
}
impl Torrent {
    pub fn new(river: &River) -> Self {
        Self {
            depth: vec![0.0; river.reaches.len()],
            wet: vec![0.0; river.reaches.len()],
            basins: vec![(0.0, 0.0, [0.0; 3]); river.file.inflows.len()],
        }
    }
    /// `rain` is in mm/h and `wetness` the curve number, both per inflow.
    pub fn advance(&mut self, river: &River, rain: &[f64], wetness: &[f64], dt: f64) {
        let mut enters = vec![0.0; self.wet.len()];
        for (i, inflow) in river.file.inflows.iter().enumerate() {
            let (total, run, tanks) = &mut self.basins[i];
            *total += rain[i] * dt / 3600.0;
            let now = runoff_mm(*total, wetness[i]);
            let mut moving = (now - *run) * 1e-3 * inflow.area_km2 * 1e6;
            *run = now;
            let hold = 0.6 * concentration_min(inflow) * 60.0 / 3.0;
            for t in tanks.iter_mut() {
                *t += moving;
                moving = *t * (dt / hold).min(1.0);
                *t -= moving;
            }
            enters[river.reach_at(inflow.joins_m)] += moving / dt;
        }
        let rough = river.file.roughness;
        let mut above = 0.0;
        for (i, r) in river.reaches.iter().enumerate() {
            let leaving = flow(r, rough, self.depth[i]);
            // No reach can lose more water than it holds.
            let leaving = leaving.min(self.wet[i] * river.reach_m / dt);
            self.wet[i] += (above + enters[i] - leaving) * dt / river.reach_m;
            above = leaving;
        }
        for (i, r) in river.reaches.iter().enumerate() {
            self.depth[i] = depth_where(|d| area(r, d), self.wet[i]);
        }
    }
}
