//! Wind near the ground over hills, from several stations.
//!
//! Air cannot pass through a hill or pile up in front of it. This finds the
//! smallest change to an even wind that keeps the air's volume and follows the
//! ground (Sherman 1978; the same principle as the WindNinja program of the US
//! Forest Service). Wind speeds up over crests, slows in sheltered places and
//! turns along valleys.
//!
//! The answer is proportional to the even wind, so two solutions, one for wind
//! towards the east and one towards the north, give every other by adding them
//! up. They are computed once for each map.
//!
//! What it leaves out: eddies behind steep slopes, winds that the sun or the
//! fire itself drives, and warm air that a cold layer holds down.

use crate::{
    fire::Wind,
    region::{distance, Grid, Region},
    Time,
};
use std::collections::VecDeque;

type V2 = [f64; 2];
type M2 = [[f64; 2]; 2];
const EVEN: M2 = [[1.0, 0.0], [0.0, 1.0]];

/// Heights of the layers above the ground, in metres. The lowest one is centred
/// on 10 m, where wind is measured.
const LAYERS: [f64; 12] = [
    0.0, 20.0, 45.0, 80.0, 130.0, 200.0, 300.0, 450.0, 680.0, 1020.0, 1550.0, 2400.0,
];
const NZ: usize = LAYERS.len();
/// Roughness of bushland and open woods, in metres.
const ROUGH: f64 = 0.4;
/// Widest map, in columns. Larger maps get wider columns.
const WIDEST: f64 = 110.0;
/// Extra columns around the map, so that its edge does not disturb the answer.
const BORDER: usize = 5;

/// An even wind, as a multiple of its speed at 10 m.
fn profile(z: f64) -> f64 {
    let at = |z: f64| ((z.min(400.0) + ROUGH) / ROUGH).ln();
    at(z) / at(10.0)
}

/// How hills change an even wind, for each column of a coarse grid.
pub struct Hills {
    nx: usize,
    ny: usize,
    size: V2,
    /// Turns the even wind (east, north) into the wind at 10 m.
    change: Vec<M2>,
}

impl Hills {
    pub fn new(r: &Region) -> Self {
        Self::over(&r.grid, &r.height, profile)
    }

    fn over(grid: &Grid, height: &[f32], profile: fn(f64) -> f64) -> Self {
        let [w, h] = grid.cell_m();
        let (wide, tall) = (w * grid.cols as f64, h * grid.rows as f64);
        let size = (wide.max(tall) / WIDEST).max(150.0);
        let (mx, my) = (
            (wide / size).round().max(4.0) as usize,
            (tall / size).round().max(4.0) as usize,
        );
        let size = [wide / mx as f64, tall / my as f64];
        // Mean height around each corner of the columns.
        let corner = |i: usize, j: usize| {
            let clamp = |v: usize, n: usize| v.saturating_sub(BORDER).min(n) as f64;
            let at = [clamp(i, mx) * size[0], clamp(j, my) * size[1]];
            let span = |v: f64, half: f64, cell: f64, n: usize| {
                let lo = (((v - half) / cell).floor().max(0.0) as usize).min(n - 1);
                let hi = (((v + half) / cell).ceil() as usize).clamp(lo + 1, n);
                lo..hi
            };
            let (mut sum, mut n) = (0.0, 0.0);
            for y in span(at[1], size[1] / 2.0, h, grid.rows) {
                for x in span(at[0], size[0] / 2.0, w, grid.cols) {
                    sum += f64::from(height[y * grid.cols + x]);
                    n += 1.0;
                }
            }
            sum / n
        };
        let (nx, ny) = (mx + 2 * BORDER, my + 2 * BORDER);
        let ground: Vec<f64> = (0..=ny)
            .flat_map(|j| (0..=nx).map(move |i| (i, j)))
            .map(|(i, j)| corner(i, j))
            .collect();
        let all = Solver::new(nx, ny, size, &ground, profile).solve();
        let change = (0..my)
            .flat_map(|j| (0..mx).map(move |i| (j + BORDER) * nx + i + BORDER))
            .map(|c| all[c])
            .collect();
        Self {
            nx: mx,
            ny: my,
            size,
            change,
        }
    }

    pub fn len(&self) -> usize {
        self.change.len()
    }
    pub fn is_empty(&self) -> bool {
        self.change.is_empty()
    }
    /// The column that holds a point. None outside the map.
    pub fn column(&self, m: V2) -> Option<usize> {
        let (i, j) = (m[0] / self.size[0], m[1] / self.size[1]);
        let inside = i >= 0.0 && j >= 0.0 && i < self.nx as f64 && j < self.ny as f64;
        inside.then(|| j as usize * self.nx + i as usize)
    }
    /// Column of each cell of the map.
    pub fn columns(&self, grid: &Grid) -> Vec<u32> {
        (0..grid.len())
            .map(|c| self.column(grid.middle(c)).unwrap_or(0) as u32)
            .collect()
    }
    pub fn middle(&self, column: usize) -> V2 {
        [
            ((column % self.nx) as f64 + 0.5) * self.size[0],
            ((column / self.nx) as f64 + 0.5) * self.size[1],
        ]
    }
    pub fn apply(&self, column: usize, even: V2) -> V2 {
        times(&self.change[column], even)
    }
    /// The even wind behind a reading, free of the hills around the station. A
    /// station in deep shelter says little, so the correction stays within a
    /// factor of two.
    pub fn undo(&self, m: V2, read: V2) -> V2 {
        let Some(c) = self.column(m) else { return read };
        let [[a, b], [c, d]] = self.change[c];
        let det = a * d - b * c;
        if det < 0.05 {
            return read;
        }
        let free = [
            (d * read[0] - b * read[1]) / det,
            (a * read[1] - c * read[0]) / det,
        ];
        let (was, is) = (read[0].hypot(read[1]), free[0].hypot(free[1]));
        if is < 1e-9 {
            return read;
        }
        let k = (is / was).clamp(0.5, 2.0) * was / is;
        [free[0] * k, free[1] * k]
    }
}

fn times(m: &M2, v: V2) -> V2 {
    [
        m[0][0] * v[0] + m[0][1] * v[1],
        m[1][0] * v[0] + m[1][1] * v[1],
    ]
}

/// One station's wind, freed of the hills around it.
#[derive(Debug, Clone, Copy)]
pub struct Free {
    /// None if the station's place is not known: it then counts everywhere alike.
    pub at: Option<V2>,
    pub wind: V2,
}
/// The even wind at a point. Near stations count more.
pub fn between(stations: &[Free], m: V2) -> Option<V2> {
    let (mut sum, mut all) = ([0.0; 2], 0.0);
    for s in stations {
        let away = s.at.map_or(10_000.0, |p| distance(p, m));
        let w = 1.0 / (away * away + 2000.0 * 2000.0);
        sum = [sum[0] + w * s.wind[0], sum[1] + w * s.wind[1]];
        all += w;
    }
    (all > 0.0).then(|| [sum[0] / all, sum[1] / all])
}

/// A reading this old says nothing about the wind any more, if others are newer.
const STALE: Time = 2 * 3600 + 600;
/// How well one station stands for the wind elsewhere, before others can be
/// compared with it: its direction in degrees and its strength as a logarithm.
pub const ALONE: [f64; 2] = [15.0, 0.15];

/// A station and what it has reported.
#[derive(Debug, Clone, Default)]
pub struct Station {
    /// Metres on the map's grid, also for a station beyond its edge.
    pub at: Option<V2>,
    pub read: VecDeque<(Time, Wind)>,
}

/// The stations together.
#[derive(Debug, Clone, Default)]
pub struct Stations(pub Vec<Station>);

impl Stations {
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|s| s.read.is_empty())
    }
    /// What each station says at a moment, freed of its hills. Before the first
    /// reading, the first one stands in.
    pub fn at(&self, hills: Option<&Hills>, t: Time) -> Vec<Free> {
        let last = |s: &Station| {
            let i = s.read.partition_point(|r| r.0 <= t).max(1) - 1;
            s.read.get(i).copied()
        };
        let newest = self.0.iter().filter_map(last).map(|r| r.0).max();
        self.0
            .iter()
            .filter_map(|s| {
                let (when, wind) = last(s)?;
                if when + STALE < newest?.min(t) {
                    return None;
                }
                let read = wind.vector();
                let free = s.at.zip(hills).map_or(read, |(at, h)| h.undo(at, read));
                Some(Free {
                    at: s.at,
                    wind: free,
                })
            })
            .collect()
    }
    /// The wind at a point, with the hills around it.
    pub fn wind(&self, hills: Option<&Hills>, t: Time, m: V2) -> Option<Wind> {
        let even = between(&self.at(hills, t), m)?;
        let column = hills.and_then(|h| Some((h, h.column(m)?)));
        Some(Wind::of(column.map_or(even, |(h, c)| h.apply(c, even))))
    }
    /// How far the wind may differ from what the stations say. Each station is
    /// foretold from the others: if that goes badly, trust all of them less.
    pub fn doubt(&self, hills: Option<&Hills>, t: Time) -> [f64; 2] {
        // The first guess counts like this many stations.
        const WEIGHT: f64 = 2.0;
        let all = self.at(hills, t);
        let mut sum = ALONE.map(|a| WEIGHT * a * a);
        let mut n = WEIGHT;
        for (i, s) in all.iter().enumerate() {
            let others: Vec<Free> = (0..all.len()).filter(|j| *j != i).map(|j| all[j]).collect();
            let (Some(at), Some(told)) = (s.at, between(&others, s.at.unwrap_or_default())) else {
                continue;
            };
            let (told, is) = (Wind::of(told), Wind::of(s.wind));
            // In a light breeze the direction means little.
            if at[0].is_finite() && told.speed > 2.0 && is.speed > 2.0 {
                let off = told.heading() - is.heading();
                sum[0] += off.sin().atan2(off.cos()).to_degrees().powi(2);
                sum[1] += (told.speed / is.speed).ln().powi(2);
                n += 1.0;
            }
        }
        [(sum[0] / n).sqrt().min(40.0), (sum[1] / n).sqrt().min(0.5)]
    }
}

/// Finite elements: eight-cornered blocks between the layers.
struct Solver {
    nx: usize,
    ny: usize,
    size: V2,
    /// Height of every node, and the matrix of every block.
    z: Vec<f64>,
    blocks: Vec<[f32; 36]>,
    push: [Vec<f64>; 2],
    profile: fn(f64) -> f64,
}

/// Row and column of each stored entry of a symmetric 8 by 8 matrix.
const PAIRS: [(usize, usize); 36] = {
    let mut out = [(0, 0); 36];
    let (mut a, mut n) = (0, 0);
    while a < 8 {
        let mut b = a;
        while b < 8 {
            out[n] = (a, b);
            n += 1;
            b += 1;
        }
        a += 1;
    }
    out
};

impl Solver {
    fn new(nx: usize, ny: usize, size: V2, ground: &[f64], profile: fn(f64) -> f64) -> Self {
        let n = (nx + 1) * (ny + 1) * NZ;
        // Layers follow the ground below and flatten towards a level top.
        let low = ground.iter().copied().fold(f64::INFINITY, f64::min);
        let high = ground.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let top = high + LAYERS[NZ - 1];
        let z = ground
            .iter()
            .flat_map(|g| {
                let extra = top - g - LAYERS[NZ - 1];
                debug_assert!(extra <= high - low + 1e-6);
                LAYERS.map(|l| g + l + extra * (l / LAYERS[NZ - 1]).powi(2))
            })
            .collect();
        let mut s = Self {
            nx,
            ny,
            size,
            z,
            blocks: Vec::with_capacity(nx * ny * (NZ - 1)),
            push: [vec![0.0; n], vec![0.0; n]],
            profile,
        };
        for j in 0..ny {
            for i in 0..nx {
                for k in 0..NZ - 1 {
                    s.add_block(i, j, k);
                }
            }
        }
        s
    }
    fn nodes(&self, i: usize, j: usize, k: usize) -> [usize; 8] {
        std::array::from_fn(|a| {
            let (di, dj, dk) = (a & 1, a >> 1 & 1, a >> 2);
            ((j + dj) * (self.nx + 1) + i + di) * NZ + k + dk
        })
    }
    /// Slopes of the eight corner functions at a point of the block, its
    /// volume factor, and the height above the ground there.
    fn slopes(&self, nodes: &[usize; 8], p: [f64; 3]) -> ([[f64; 3]; 8], f64, f64) {
        let side = |a: usize, d: usize| if a >> d & 1 == 1 { 1.0 } else { -1.0 };
        let part = |a: usize, d: usize| (1.0 + side(a, d) * p[d]) / 2.0;
        let raw: [[f64; 3]; 8] = std::array::from_fn(|a| {
            [
                side(a, 0) / 2.0 * part(a, 1) * part(a, 2),
                part(a, 0) * side(a, 1) / 2.0 * part(a, 2),
                part(a, 0) * part(a, 1) * side(a, 2) / 2.0,
            ]
        });
        let (mut dz, mut above) = ([0.0; 3], 0.0);
        for a in 0..8 {
            for d in 0..3 {
                dz[d] += raw[a][d] * self.z[nodes[a]];
            }
            let ground = self.z[nodes[a] / NZ * NZ];
            above += part(a, 0) * part(a, 1) * part(a, 2) * (self.z[nodes[a]] - ground);
        }
        let half = [self.size[0] / 2.0, self.size[1] / 2.0];
        let real = raw.map(|g| {
            let up = g[2] / dz[2];
            [
                (g[0] - dz[0] * up) / half[0],
                (g[1] - dz[1] * up) / half[1],
                up,
            ]
        });
        (real, half[0] * half[1] * dz[2], above)
    }
    fn add_block(&mut self, i: usize, j: usize, k: usize) {
        const G: f64 = 0.577_350_269_189_625_8;
        let nodes = self.nodes(i, j, k);
        let mut m = [0.0_f64; 36];
        for q in 0..8 {
            let p = std::array::from_fn(|d| if q >> d & 1 == 1 { G } else { -G });
            let (g, volume, above) = self.slopes(&nodes, p);
            for (entry, (a, b)) in m.iter_mut().zip(PAIRS) {
                *entry += volume * (g[a][0] * g[b][0] + g[a][1] * g[b][1] + g[a][2] * g[b][2]);
            }
            let even = (self.profile)(above);
            for a in 0..8 {
                for d in 0..2 {
                    self.push[d][nodes[a]] -= volume * even * g[a][d];
                }
            }
        }
        self.blocks.push(m.map(|v| v as f32));
    }
    /// Air flows freely through the sides and the top. There the answer is zero.
    fn open(&self, node: usize) -> bool {
        let (column, k) = (node / NZ, node % NZ);
        let (i, j) = (column % (self.nx + 1), column / (self.nx + 1));
        i == 0 || j == 0 || i == self.nx || j == self.ny || k == NZ - 1
    }
    fn multiply(&self, x: &[f64], open: &[bool]) -> Vec<f64> {
        let mut out = vec![0.0; x.len()];
        let mut block = self.blocks.iter();
        for j in 0..self.ny {
            for i in 0..self.nx {
                for k in 0..NZ - 1 {
                    let (nodes, Some(m)) = (self.nodes(i, j, k), block.next()) else {
                        break;
                    };
                    let v = nodes.map(|n| x[n]);
                    let mut r = [0.0; 8];
                    for (e, (a, b)) in m.iter().zip(PAIRS) {
                        let e = f64::from(*e);
                        r[a] += e * v[b];
                        if a != b {
                            r[b] += e * v[a];
                        }
                    }
                    for a in 0..8 {
                        out[nodes[a]] += r[a];
                    }
                }
            }
        }
        for (o, open) in out.iter_mut().zip(open) {
            if *open {
                *o = 0.0;
            }
        }
        out
    }
    /// The main diagonal and the links between neighbours in a column.
    fn columns(&self) -> (Vec<f64>, Vec<f64>) {
        let mut main = vec![0.0; self.z.len()];
        let mut up = vec![0.0; self.z.len()];
        let mut block = self.blocks.iter();
        for j in 0..self.ny {
            for i in 0..self.nx {
                for k in 0..NZ - 1 {
                    let (nodes, Some(m)) = (self.nodes(i, j, k), block.next()) else {
                        break;
                    };
                    for (e, (a, b)) in m.iter().zip(PAIRS) {
                        if a == b {
                            main[nodes[a]] += f64::from(*e);
                        } else if b == a + 4 {
                            up[nodes[a]] += f64::from(*e);
                        }
                    }
                }
            }
        }
        (main, up)
    }

    /// The change of an even wind in each column at 10 m.
    fn solve(&self) -> Vec<M2> {
        let open: Vec<bool> = (0..self.z.len()).map(|n| self.open(n)).collect();
        let (main, up) = self.columns();
        // Solving each column by itself first takes care of the thin layers.
        let guess = |r: &[f64]| {
            let mut x = vec![0.0; r.len()];
            for c in (0..r.len()).step_by(NZ) {
                if open[c] {
                    continue;
                }
                let (mut f, mut g) = ([0.0; NZ], [0.0; NZ]);
                for k in 0..NZ - 1 {
                    let below = if k > 0 { up[c + k - 1] } else { 0.0 };
                    let (fb, gb) = if k > 0 {
                        (f[k - 1], g[k - 1])
                    } else {
                        (0.0, 0.0)
                    };
                    let d = main[c + k] - below * fb;
                    f[k] = if k + 1 < NZ - 1 { up[c + k] / d } else { 0.0 };
                    g[k] = (r[c + k] - below * gb) / d;
                }
                for k in (0..NZ - 1).rev() {
                    x[c + k] = g[k] - f[k] * x[c + k + 1];
                }
            }
            x
        };
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        let answers: Vec<Vec<f64>> = self
            .push
            .iter()
            .map(|push| {
                let mut r: Vec<f64> = push
                    .iter()
                    .zip(&open)
                    .map(|(p, open)| if *open { 0.0 } else { *p })
                    .collect();
                let mut x = vec![0.0; r.len()];
                let mut z = guess(&r);
                let mut p = z.clone();
                let mut rz = dot(&r, &z);
                let enough = rz * 1e-8;
                for _ in 0..400 {
                    if rz <= enough || rz <= 0.0 {
                        break;
                    }
                    let q = self.multiply(&p, &open);
                    let a = rz / dot(&p, &q);
                    for n in 0..x.len() {
                        x[n] += a * p[n];
                        r[n] -= a * q[n];
                    }
                    z = guess(&r);
                    let next = dot(&r, &z);
                    let b = next / rz;
                    rz = next;
                    for n in 0..p.len() {
                        p[n] = z[n] + b * p[n];
                    }
                }
                x
            })
            .collect();
        (0..self.ny)
            .flat_map(|j| (0..self.nx).map(move |i| (i, j)))
            .map(|(i, j)| {
                let nodes = self.nodes(i, j, 0);
                let (g, _, above) = self.slopes(&nodes, [0.0; 3]);
                let even = (self.profile)(above);
                let mut m = EVEN;
                for (from, x) in answers.iter().enumerate() {
                    for to in 0..2 {
                        let pull: f64 = (0..8).map(|a| x[nodes[a]] * g[a][to]).sum();
                        m[to][from] = if to == from { 1.0 } else { 0.0 } + pull / even;
                    }
                }
                m
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Grid {
        Grid {
            cols: 160,
            rows: 120,
            step: [0.0009, 0.0009],
            corner: [0.0, 20.0],
        }
    }
    fn land(f: impl Fn(V2) -> f64) -> Vec<f32> {
        let g = grid();
        (0..g.len()).map(|c| f(g.middle(c)) as f32).collect()
    }
    fn at(h: &Hills, x: f64, y: f64, even: V2) -> V2 {
        h.apply(h.column([x, y]).unwrap(), even)
    }

    #[test]
    fn flat_ground_changes_nothing() {
        let h = Hills::over(&grid(), &land(|_| 300.0), profile);
        for c in 0..h.len() {
            let [u, v] = h.apply(c, [3.0, 4.0]);
            assert!((u - 3.0).abs() < 1e-6 && (v - 4.0).abs() < 1e-6);
        }
    }

    /// Air without friction over a low bell-shaped ridge: the textbook answer
    /// for the crest is a rise of height over half-width.
    #[test]
    fn a_low_ridge_speeds_the_wind_up_as_theory_says() {
        let (high, half) = (40.0, 800.0);
        let ridge = land(|m| high / (1.0 + ((m[0] - 8000.0) / half).powi(2)));
        let h = Hills::over(&grid(), &ridge, |_| 1.0);
        let gain = at(&h, 8000.0, 6000.0, [1.0, 0.0])[0] - 1.0;
        let theory = high / half;
        assert!((gain / theory - 1.0).abs() < 0.2, "{gain} not {theory}");
        // Wind along the ridge hardly notices it.
        assert!((at(&h, 8000.0, 6000.0, [0.0, 1.0])[1] - 1.0).abs() < 0.01);
    }

    #[test]
    fn a_valley_turns_the_wind_along_itself() {
        // A valley from south-west to north-east, and wind from the west.
        let valley = land(|m| {
            let off = ((m[0] - 8000.0) - (m[1] - 6000.0)) / 2f64.sqrt();
            500.0 * (1.0 - (-(off / 900.0).powi(2)).exp())
        });
        let h = Hills::over(&grid(), &valley, profile);
        let [u, v] = at(&h, 8000.0, 6000.0, [10.0, 0.0]);
        let turned = v.atan2(u).to_degrees();
        assert!((5.0..45.0).contains(&turned), "{turned}");
        assert!(u.hypot(v) < 10.0);
    }

    #[test]
    fn a_station_on_a_crest_is_read_rightly() {
        let hill = land(|m| {
            let r2 = (m[0] - 8000.0).powi(2) + (m[1] - 6000.0).powi(2);
            300.0 * (-r2 / 1200_f64.powi(2)).exp()
        });
        let h = Hills::over(&grid(), &hill, profile);
        let even = [6.0, -3.0];
        let read = at(&h, 8000.0, 6000.0, even);
        assert!(read[0].hypot(read[1]) > 1.15 * even[0].hypot(even[1]));
        let back = h.undo([8000.0, 6000.0], read);
        assert!((back[0] - 6.0).abs() < 1e-9 && (back[1] + 3.0).abs() < 1e-9);
        // A station beyond the map is taken as it is.
        assert_eq!(h.undo([-5000.0, 0.0], [1.0, 2.0]), [1.0, 2.0]);
    }

    #[test]
    fn stations_that_disagree_are_trusted_less() {
        let station = |x: f64, speed: f64, from: f64| Station {
            at: Some([x, 0.0]),
            read: [(1000, Wind { speed, from })].into(),
        };
        let one = Stations(vec![station(0.0, 10.0, 270.0)]);
        assert_eq!(one.doubt(None, 1000), ALONE);
        let agree = Stations(vec![station(0.0, 10.0, 270.0), station(9e3, 10.0, 272.0)]);
        let argue = Stations(vec![station(0.0, 10.0, 270.0), station(9e3, 5.0, 330.0)]);
        assert!(agree.doubt(None, 1000)[0] < 15.0);
        assert!(argue.doubt(None, 1000)[0] > 35.0 && argue.doubt(None, 1000)[1] > 0.3);
        // One that fell silent hours ago no longer counts.
        let mut late = argue.clone();
        late.0[0].read.push_back((
            20_000,
            Wind {
                speed: 8.0,
                from: 200.0,
            },
        ));
        let w = late.wind(None, 20_000, [9e3, 0.0]).unwrap();
        assert!((w.from - 200.0).abs() < 1e-6 && (w.speed - 8.0).abs() < 1e-9);
    }

    #[test]
    fn near_stations_count_more() {
        let s = |x: f64, wind: V2| Free {
            at: Some([x, 0.0]),
            wind,
        };
        let two = [s(0.0, [10.0, 0.0]), s(20_000.0, [0.0, 10.0])];
        let near = between(&two, [500.0, 0.0]).unwrap();
        assert!(near[0] > 9.5 && near[1] < 0.5);
        let mid = between(&two, [10_000.0, 0.0]).unwrap();
        assert!((mid[0] - 5.0).abs() < 1e-9 && (mid[1] - 5.0).abs() < 1e-9);
        assert!(between(&[], [0.0; 2]).is_none());
    }
}
