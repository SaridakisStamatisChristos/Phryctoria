//! The height of a river from a few seconds of film.
//!
//! Running water moves and the wall beside it does not. Along a line drawn from
//! the river bed up the wall, the water's edge is where the movement ends. Two
//! marks of known height turn that point into metres. The result goes to an
//! ordinary level sensor in the sensor list, which holds the limits.

use super::Plane;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gauge {
    /// The entry in the sensor list that gets the level, and its field.
    pub sensor: String,
    pub field: String,
    /// The lower and the upper mark: across and down as shares of the picture,
    /// and the level there in metres.
    pub marks: [[f64; 3]; 2],
}

impl Gauge {
    pub fn is_valid(&self) -> bool {
        let [a, b] = self.marks;
        let inside = |m: [f64; 3]| (0.0..=1.0).contains(&m[0]) && (0.0..=1.0).contains(&m[1]);
        inside(a)
            && inside(b)
            && b[2] > a[2]
            && b[2].is_finite()
            && (a[0] - b[0]).hypot(a[1] - b[1]) >= 0.05
    }
}

/// Points along the line, and how far to each side the film is averaged.
const POINTS: usize = 240;
const SIDE: i32 = 8;
/// Water must move this much more than the wall, or nothing is said.
const CLEARLY: f32 = 2.0;
/// The shortest stretch at either end that proves there is water, or wall.
const END: usize = 8;

/// The level in metres, or none if the edge is not clear: fog, darkness, still
/// water, a shaking camera, or a river below or above both marks.
pub fn level(film: &[Plane], g: &Gauge) -> Option<f64> {
    let first = film.first()?;
    let (w, h) = (first.width, first.height);
    if film.len() < 4 || film.iter().any(|p| (p.width, p.height) != (w, h)) {
        return None;
    }
    let [a, b] = g.marks;
    let (dx, dy) = ((b[0] - a[0]) * w as f64, (b[1] - a[1]) * h as f64);
    let length = dx.hypot(dy);
    let (sx, sy) = (-dy / length, dx / length);
    let frames = film.len() as f32;
    // How much each point of the line changes from picture to picture.
    let moves: Vec<f32> = (0..POINTS)
        .map(|i| {
            let t = (i as f64 + 0.5) / POINTS as f64;
            let (cx, cy) = (a[0] * w as f64 + dx * t, a[1] * h as f64 + dy * t);
            let (mut sum, mut n) = (0.0, 0);
            for k in -SIDE..=SIDE {
                let (x, y) = (cx + sx * f64::from(k), cy + sy * f64::from(k));
                if x < 0.0 || y < 0.0 || x >= w as f64 || y >= h as f64 {
                    continue;
                }
                let at = |p: &Plane| p.at(x as usize, y as usize);
                let mean = film.iter().map(at).sum::<f32>() / frames;
                let var = film.iter().map(|p| (at(p) - mean).powi(2)).sum::<f32>() / frames;
                sum += var.sqrt();
                n += 1;
            }
            // A floor, so that a perfectly still wall gives no wild ratio.
            (sum / n.max(1) as f32 + 1.0 / 512.0).ln()
        })
        .collect();
    // The split that leaves the least spread on both of its sides.
    let mut best: Option<(f32, usize, f32)> = None;
    let total: f32 = moves.iter().sum();
    let mut below: f32 = moves[..END].iter().sum();
    for (cut, next) in moves.iter().enumerate().take(POINTS - END + 1).skip(END) {
        let (n, m) = (cut as f32, (POINTS - cut) as f32);
        let (lo, hi) = (below / n, (total - below) / m);
        let gain = n * m * (lo - hi).powi(2);
        if best.is_none_or(|b| gain > b.0) {
            best = Some((gain, cut, lo - hi));
        }
        below += next;
    }
    let (_, cut, step) = best?;
    if step < CLEARLY.ln() {
        return None;
    }
    // Both sides must keep to their kind near the edge: waves below, wall above.
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    let here = mean(&moves[cut - END..cut]) - mean(&moves[cut..cut + END]);
    if here < CLEARLY.ln() / 2.0 {
        return None;
    }
    Some(a[2] + (b[2] - a[2]) * cut as f64 / POINTS as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gauge() -> Gauge {
        Gauge {
            sensor: "a840410000000011".into(),
            field: "level".into(),
            marks: [[0.5, 0.9, 0.0], [0.5, 0.1, 4.0]],
        }
    }
    /// A wall with fixed stains over water with ripples. `top` is the water's edge
    /// as a share of the height; `shake` moves the whole picture.
    fn film(top: f32, ripple: f32, shake: bool) -> Vec<Plane> {
        let (w, h) = (320, 240);
        let hash = |a: usize, b: usize, c: usize| {
            let x = (a * 374_761_393 + b * 668_265_263 + c * 2_147_483_647) as u32;
            let x = (x ^ (x >> 13)).wrapping_mul(1_274_126_177);
            (x >> 16) as f32 / 65_536.0
        };
        (0..12)
            .map(|t| {
                let off = if shake { t * 7 % 5 } else { 0 };
                let cells = (0..w * h)
                    .map(|i| {
                        let (x, y) = (i % w + off, i / w);
                        let noise = hash(i, t, 1) * 0.01;
                        if (y as f32) < top * h as f32 {
                            0.5 + 0.3 * hash(x / 4, y / 4, 0) + noise
                        } else {
                            0.35 + ripple * hash(x / 5, y / 3, t + 9) + noise
                        }
                    })
                    .collect();
                Plane::new(w, h, cells).unwrap()
            })
            .collect()
    }

    #[test]
    fn the_edge_is_found_within_a_few_centimetres() {
        for top in [0.2, 0.35, 0.5, 0.7, 0.8] {
            let want = f64::from(0.9 - top) / 0.8 * 4.0;
            let got = level(&film(top, 0.2, false), &gauge()).unwrap();
            assert!((got - want).abs() < 0.06, "{got} is not {want}");
        }
    }
    #[test]
    fn what_is_unclear_gives_no_level() {
        let g = gauge();
        assert_eq!(level(&film(0.5, 0.0, false), &g), None, "still water");
        assert_eq!(level(&film(0.5, 0.2, true), &g), None, "a shaking camera");
        assert_eq!(level(&film(1.0, 0.2, false), &g), None, "below the marks");
        assert_eq!(level(&film(0.0, 0.2, false), &g), None, "above the marks");
        assert_eq!(level(&film(0.5, 0.2, false)[..3], &g), None, "too short");
        assert_eq!(level(&[], &g), None);
    }
}
