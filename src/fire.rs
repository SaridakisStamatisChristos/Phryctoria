//! How a wildfire spreads over real ground.
//!
//! Head speed follows the 10% rule for forest and shrubland (Cruz and Alexander
//! 2019), the shape is the wind-driven ellipse of Alexander (1985), uphill speed
//! doubles every 10 degrees (McArthur) and downhill speed follows kataburn
//! (Sullivan et al. 2014). Arrival times are shortest travel times over the
//! grid, in the manner of Finney (2002). Embers start new fires ahead of the
//! front; `data/EMBERS.md` gives the reason for each of their settings.

use crate::{
    region::{Fuel, Grid, Region},
    rng::Rng,
    wind::Hills,
};
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashMap},
    sync::OnceLock,
};

/// Mean wind at 10 m. `from` is where it blows from, in degrees from north.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Wind {
    pub speed: f64,
    pub from: f64,
}
impl Wind {
    /// The direction the wind blows towards, as an angle from east.
    pub fn heading(self) -> f64 {
        (270.0 - self.from).to_radians()
    }
    /// Its parts towards the east and the north.
    pub fn vector(self) -> [f64; 2] {
        let (s, c) = self.heading().sin_cos();
        [self.speed * c, self.speed * s]
    }
    pub fn of([u, v]: [f64; 2]) -> Self {
        Self {
            speed: u.hypot(v),
            from: (270.0 - v.atan2(u).to_degrees()).rem_euclid(360.0),
        }
    }
}

/// Spread with hardly any wind, in m/s. An assumption.
const STILL: f64 = 0.03;

/// Speed of the fire's head on flat ground, in m/s.
pub fn head_speed(wind: Wind) -> f64 {
    (0.1 * wind.speed).max(STILL)
}
fn length_to_breadth(wind: Wind) -> f64 {
    let kmh = (wind.speed * 3.6).clamp(0.0, 50.0);
    1.0 + 0.0012 * kmh.powf(2.154)
}
/// Speed along `angle` (from east), in m/s, on flat forest ground.
pub fn speed_along(wind: Wind, angle: f64) -> f64 {
    let lb = length_to_breadth(wind);
    let e = (1.0 - 1.0 / (lb * lb)).sqrt();
    head_speed(wind) * (1.0 - e) / (1.0 - e * (angle - wind.heading()).cos())
}
/// Effect of a slope in the direction of travel, in degrees.
pub fn slope_factor(degrees: f64) -> f64 {
    let k = (0.069 * degrees.abs().min(30.0)).exp();
    if degrees >= 0.0 {
        k
    } else {
        k / (2.0 * k - 1.0)
    }
}

/// An ember that lights a new fire.
struct Ember {
    far: f64,
    angle: f64,
    /// Seconds until it has lit the ground.
    lands: f64,
    /// Further seconds until the new fire runs at full speed.
    grows: f64,
}
impl Ember {
    /// Wind below which trees do not throw embers, in m/s.
    const WIND: f64 = 8.0;
    /// For each hectare of forest burnt.
    const PER_HA: f64 = 0.1;
    /// The front overruns shorter ones, and the 10% rule already contains them.
    const SHORTEST: f64 = 500.0;

    fn thrown(wind: Wind, rng: &mut Rng) -> Option<Self> {
        let strength = wind.speed * 3.6 / 50.0;
        let far = 300.0 * strength * rng.factor(0.95);
        let angle = wind.heading() + 0.15 * rng.normal();
        let grows = rng.range(600.0, 1800.0);
        (Self::SHORTEST..5000.0 * strength)
            .contains(&far)
            .then_some(Self {
                far,
                angle,
                lands: far / wind.speed + 180.0,
                grows,
            })
    }
}

/// Travel in 40 directions, so that the fire's shape does not follow the grid.
const DIRS: [(i32, i32); 40] = {
    let base = [
        (1, 0),
        (1, 1),
        (2, 1),
        (1, 2),
        (3, 1),
        (1, 3),
        (3, 2),
        (2, 3),
        (6, 1),
        (1, 6),
    ];
    let mut out = [(0, 0); 40];
    let mut i = 0;
    while i < 10 {
        let (x, y) = base[i];
        out[4 * i] = (x, y);
        out[4 * i + 1] = (-y, x);
        out[4 * i + 2] = (-x, -y);
        out[4 * i + 3] = (y, -x);
        i += 1;
    }
    out
};

/// Ground prepared for spread: for each cell and direction, metres to travel
/// divided by the effect of fuel and slope. Zero means the way is blocked.
pub struct FuelBed {
    ways: Vec<[f32; 40]>,
    angles: [f64; 40],
    grid: Grid,
    woods: Vec<bool>,
    /// The hills' effect on the wind, and the column of each cell.
    air: Option<(Hills, Vec<u32>)>,
    paces: OnceLock<Vec<[f32; 40]>>,
}

/// The wind while a version of a fire burns: from `t` on, the even wind of
/// `field`, turned and made stronger alike everywhere.
pub struct Spell {
    pub t: f64,
    pub field: usize,
    /// Cosine and sine of the turn, times the strength.
    pub change: [f64; 2],
}

/// Steps of the table of paces: in m/s, and directions in a circle.
const SPEED_STEP: f64 = 0.25;
const SPEEDS: usize = 200;
const TURNS: usize = 120;

impl FuelBed {
    pub fn new(r: &Region) -> Self {
        let [w, h] = r.grid.cell_m();
        let angles = DIRS.map(|(x, y)| (f64::from(y) * h).atan2(f64::from(x) * w));
        let ways = (0..r.grid.len())
            .map(|c| {
                DIRS.map(|(dx, dy)| {
                    let blocked = 0.0;
                    let Some(to) = r.grid.step_from(c, dx, dy) else {
                        return blocked;
                    };
                    // A long step must not jump over a river or a road.
                    let steps = dx.abs().max(dy.abs());
                    let mut fuel = r.fuel[c].factor() + r.fuel[to].factor();
                    let mut open = r.fuel[c] != Fuel::None && r.fuel[to] != Fuel::None;
                    for i in 1..steps {
                        let part = |v: i32| (f64::from(v * i) / f64::from(steps)).round() as i32;
                        let between = r.grid.step_from(c, part(dx), part(dy));
                        let f = between.map_or(Fuel::None, |b| r.fuel[b]);
                        open &= f != Fuel::None;
                        fuel += f.factor();
                    }
                    if !open {
                        return blocked;
                    }
                    let flat = (f64::from(dx) * w).hypot(f64::from(dy) * h);
                    let rise = f64::from(r.height[to] - r.height[c]);
                    let slope = slope_factor(rise.atan2(flat).to_degrees());
                    (flat * f64::from(steps + 1) / (fuel * slope)) as f32
                })
            })
            .collect();
        Self {
            ways,
            angles,
            grid: r.grid,
            woods: r.fuel.iter().map(|f| *f == Fuel::Forest).collect(),
            air: r.hills.then(|| {
                let hills = Hills::new(r);
                let columns = hills.columns(&r.grid);
                (hills, columns)
            }),
            paces: OnceLock::new(),
        }
    }
    pub fn hills(&self) -> Option<&Hills> {
        self.air.as_ref().map(|a| &a.0)
    }
    /// An even wind as the hills make it at this cell.
    fn local(&self, cell: usize, even: [f64; 2]) -> [f64; 2] {
        match &self.air {
            Some((hills, columns)) => hills.apply(columns[cell] as usize, even),
            None => even,
        }
    }
    /// Seconds per metre in each direction, from a table, because a forecast asks
    /// for it millions of times.
    fn pace_in(&self, [u, v]: [f64; 2]) -> &[f32; 40] {
        let all = self.paces.get_or_init(|| {
            (0..SPEEDS * TURNS)
                .map(|i| {
                    let wind = Wind {
                        speed: (i / TURNS) as f64 * SPEED_STEP,
                        from: 270.0 - (i % TURNS) as f64 * 360.0 / TURNS as f64,
                    };
                    self.pace(wind, 1.0)
                })
                .collect()
        });
        let speed = ((u.hypot(v) / SPEED_STEP).round() as usize).min(SPEEDS - 1);
        let turn = v.atan2(u) / std::f64::consts::TAU * TURNS as f64;
        &all[speed * TURNS + (turn.round() as i64).rem_euclid(TURNS as i64) as usize]
    }
    fn to(&self, cell: usize, dir: usize) -> usize {
        let (dx, dy) = DIRS[dir];
        // Only open ways are followed, and those stay on the map.
        (cell as isize + dy as isize * self.grid.cols as isize + dx as isize) as usize
    }
    /// Seconds per metre in each direction.
    fn pace(&self, wind: Wind, scale: f64) -> [f32; 40] {
        self.angles
            .map(|a| (1.0 / (speed_along(wind, a) * scale)) as f32)
    }
    /// Where an ember from this cell lights a new fire, if it throws one.
    fn ember(&self, cell: usize, wind: Wind, many: f64, rng: &mut Rng) -> Option<(usize, Ember)> {
        if !self.woods[cell] || wind.speed <= Ember::WIND {
            return None;
        }
        let [w, h] = self.grid.cell_m();
        // Seldom more than one from a cell, as cells are about a hectare or less.
        if rng.unit() >= many * Ember::PER_HA * w * h / 1e4 {
            return None;
        }
        let e = Ember::thrown(wind, rng)?;
        let m = self.grid.middle(cell);
        let to = [m[0] + e.far * e.angle.cos(), m[1] + e.far * e.angle.sin()];
        let to = self.grid.cell(to).filter(|c| self.burns(*c))?;
        Some((to, e))
    }
    pub fn burns(&self, cell: usize) -> bool {
        self.ways[cell].iter().any(|w| *w > 0.0)
    }

    /// When the fire reaches each cell in one wind for the whole map, in seconds
    /// on the caller's clock. `weather` lists the wind from each moment on. Cells
    /// not reached before `until` stay at infinity.
    pub fn arrivals(
        &self,
        from: usize,
        start: f64,
        weather: &[(f64, Wind)],
        scale: f64,
        until: f64,
    ) -> Vec<f32> {
        let times: Vec<f32> = weather.iter().map(|w| w.0 as f32).collect();
        let winds: Vec<[f64; 2]> = weather.iter().map(|w| w.1.vector()).collect();
        self.spread(from, start, &times, |_, now| winds[now], scale, until, None)
    }

    /// The same in a wind that differs from place to place and bends around the
    /// hills. `fields` hold even winds, one for each column of [`Self::hills`],
    /// or a single one if there are none. `embers` says how many, as a multiple
    /// of the usual, and gives the seed of their random numbers.
    #[allow(clippy::too_many_arguments)]
    pub fn arrivals_in(
        &self,
        from: usize,
        start: f64,
        weather: &[Spell],
        fields: &[Vec<[f64; 2]>],
        scale: f64,
        until: f64,
        embers: (f64, u64),
    ) -> Vec<f32> {
        let times: Vec<f32> = weather.iter().map(|w| w.t as f32).collect();
        let wind = |cell: usize, now: usize| {
            let s = &weather[now];
            let column = self.air.as_ref().map_or(0, |a| a.1[cell] as usize);
            let ([u, v], [c, d]) = (fields[s.field][column], s.change);
            self.local(cell, [c * u - d * v, d * u + c * v])
        };
        self.spread(from, start, &times, wind, scale, until, Some(embers))
    }

    #[allow(clippy::too_many_arguments)]
    fn spread(
        &self,
        from: usize,
        start: f64,
        times: &[f32],
        wind: impl Fn(usize, usize) -> [f64; 2],
        scale: f64,
        until: f64,
        embers: Option<(f64, u64)>,
    ) -> Vec<f32> {
        let slower = (1.0 / scale) as f32;
        let mut embers = embers.map(|(many, seed)| (many, Rng::new(seed)));
        // Fires lit by embers, with the time each needs to reach full speed.
        let mut young: HashMap<u32, (f32, f32)> = HashMap::new();
        let mut at = vec![f32::INFINITY; self.ways.len()];
        if times.is_empty() {
            return at;
        }
        let mut next = BinaryHeap::new();
        at[from] = start as f32;
        next.push(Event(start as f32, from as u32));
        while let Some(Event(t, cell)) = next.pop() {
            let cell = cell as usize;
            if t > at[cell] {
                continue;
            }
            if t > until as f32 {
                break;
            }
            let air = wind(cell, times.partition_point(|w| *w <= t).max(1) - 1);
            let pace = self.pace_in(air);
            let wait = young.get(&(cell as u32)).filter(|y| y.0 == t);
            let wait = wait.map_or(0.0, |y| y.1);
            if let Some((many, rng)) = embers.as_mut().filter(|_| wait == 0.0) {
                if let Some((to, e)) = self.ember(cell, Wind::of(air), *many, rng) {
                    let when = t + e.lands as f32;
                    if when < at[to] {
                        at[to] = when;
                        young.insert(to as u32, (when, e.grows as f32));
                        next.push(Event(when, to as u32));
                    }
                }
            }
            let t = t + wait;
            for (d, way) in self.ways[cell].iter().enumerate() {
                if *way <= 0.0 {
                    continue;
                }
                let (to, when) = (self.to(cell, d), t + way * pace[d] * slower);
                if when < at[to] {
                    at[to] = when;
                    next.push(Event(when, to as u32));
                }
            }
        }
        for a in &mut at {
            if *a > until as f32 {
                *a = f32::INFINITY;
            }
        }
        at
    }
}

/// Earliest first in a max-heap.
#[derive(PartialEq)]
struct Event(f32, u32);
impl Eq for Event {}
impl Ord for Event {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}
impl PartialOrd for Event {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// Carbon monoxide near the ground, in ppm, from a source of `kg_s`.
/// A steady plume with Briggs' rural widths for neutral air.
pub fn smoke_ppm(source: [f64; 2], at: [f64; 2], wind: Wind, kg_s: f64) -> f64 {
    let (dx, dy) = (at[0] - source[0], at[1] - source[1]);
    let (s, c) = wind.heading().sin_cos();
    let (along, across) = (dx * c + dy * s, dy * c - dx * s);
    if along <= 0.0 {
        return 0.0;
    }
    let x = along.max(40.0);
    let wide = 0.08 * x / (1.0 + 0.0001 * x).sqrt();
    let high = 0.06 * x / (1.0 + 0.0015 * x).sqrt();
    let u = wind.speed.max(1.0);
    let kg_m3 =
        kg_s / (std::f64::consts::PI * wide * high * u) * (-0.5 * (across / wide).powi(2)).exp();
    // 1 ppm of CO is 1.15 mg/m3 at 25 °C.
    kg_m3 * 1e6 / 1.15
}

/// The fire that "really" happens in a drill. It has gusts, uneven fuel and
/// flying embers, none of which the forecast can see.
pub struct Blaze {
    pub arrived: Vec<f32>,
    next: BinaryHeap<Event>,
    /// Cells still giving off smoke, oldest first.
    smoking: Vec<(u32, f32)>,
    now: f64,
}
impl Blaze {
    const FLAMES: f32 = 900.0;
    const SMOULDER: f32 = 7200.0;

    pub fn new(cells: usize) -> Self {
        Self {
            arrived: vec![f32::INFINITY; cells],
            next: BinaryHeap::new(),
            smoking: Vec::new(),
            now: 0.0,
        }
    }
    pub fn ignite(&mut self, cell: usize, at: f64) {
        self.next.push(Event(at as f32, cell as u32));
    }
    pub fn is_burning(&self) -> bool {
        !self.smoking.is_empty()
    }
    /// `wind` is the even wind, before the hills change it.
    pub fn advance(&mut self, bed: &FuelBed, wind: Wind, to: f64, rng: &mut Rng) {
        let wind = wind.vector();
        self.now = to;
        while self.next.peek().is_some_and(|e| f64::from(e.0) <= to) {
            let Some(Event(t, cell)) = self.next.pop() else {
                break;
            };
            let cell = cell as usize;
            if self.arrived[cell].is_finite() || !bed.burns(cell) {
                continue;
            }
            self.arrived[cell] = t;
            self.smoking.push((cell as u32, t));
            let wind = Wind::of(bed.local(cell, wind));
            let gust = Wind {
                speed: wind.speed * rng.factor(0.15),
                from: wind.from + 8.0 * rng.normal(),
            };
            // Uneven fuel lets a fire find quick ways round slow ones. This keeps
            // its average at the rule's.
            let pace = bed.pace(gust, 0.83);
            let patch = rng.factor(0.25) as f32;
            for (d, way) in bed.ways[cell].iter().enumerate() {
                if *way > 0.0 {
                    let to = bed.to(cell, d);
                    if !self.arrived[to].is_finite() {
                        self.next.push(Event(t + way * pace[d] * patch, to as u32));
                    }
                }
            }
            if let Some((to, e)) = bed.ember(cell, gust, 1.0, rng) {
                self.next
                    .push(Event(t + (e.lands + e.grows) as f32, to as u32));
            }
        }
        let now = to as f32;
        self.smoking.retain(|(_, t)| now - t < Self::SMOULDER);
    }
    /// Smoke at a point, in ppm of carbon monoxide.
    pub fn smoke(&self, r: &Region, wind: Wind, at: [f64; 2]) -> f64 {
        let [w, h] = r.grid.cell_m();
        // 1.5 kg of fuel per square metre, 9% of it turning into CO.
        let full = w * h * 1.5 * 0.09 / f64::from(Self::FLAMES);
        let now = self.now as f32;
        self.smoking
            .iter()
            .map(|(c, t)| {
                let age = now - t;
                let share = if age < Self::FLAMES {
                    (age / 300.0).clamp(0.02, 1.0)
                } else {
                    0.1
                };
                smoke_ppm(
                    r.grid.middle(*c as usize),
                    at,
                    wind,
                    full * f64::from(share),
                )
            })
            .sum()
    }
    pub fn burning(&self, cell: usize) -> bool {
        let t = self.arrived[cell];
        t.is_finite() && self.now as f32 - t < Self::FLAMES
    }
}
