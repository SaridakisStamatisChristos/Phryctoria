//! Fire in the picture of a thermal camera.

use super::{Plane, Spot};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Degrees Celsius of the darkest and the brightest value. Cameras that pick
    /// a new scale for every picture cannot be used. For a 16-bit picture in
    /// hundredths of a kelvin this is [-273.15, 382.2].
    pub scale: [f32; 2],
    /// This hot is fire.
    #[serde(default = "hot")]
    pub hot: f32,
    /// A far fire fills only part of a pixel and looks cooler. So this much
    /// hotter than its surroundings counts too, above `least`.
    #[serde(default = "over")]
    pub over: f32,
    #[serde(default = "least")]
    pub least: f32,
    /// Smallest size in pixels.
    #[serde(default = "two")]
    pub pixels: usize,
}
fn hot() -> f32 {
    150.0
}
fn over() -> f32 {
    35.0
}
fn least() -> f32 {
    60.0
}
fn two() -> usize {
    2
}

impl Settings {
    pub fn is_valid(&self) -> bool {
        let [lo, hi] = self.scale;
        let numbers = [lo, hi, self.hot, self.over, self.least];
        numbers.iter().all(|v| v.is_finite())
            && lo < hi
            && self.least < hi
            && self.least <= self.hot
            && self.over > 0.0
            && self.pixels > 0
    }
    /// Temperatures from values between 0 and 1.
    pub fn degrees(&self, mut p: Plane) -> Plane {
        let [lo, hi] = self.scale;
        for v in &mut p.cells {
            *v = lo + *v * (hi - lo);
        }
        p
    }
}

/// Sums over any rectangle in one step.
struct Sums(usize, Vec<f64>);
impl Sums {
    fn new(p: &Plane) -> Self {
        let w = p.width + 1;
        let mut s = vec![0.0; w * (p.height + 1)];
        for y in 0..p.height {
            let mut row = 0.0;
            for x in 0..p.width {
                row += f64::from(p.at(x, y));
                s[(y + 1) * w + x + 1] = s[y * w + x + 1] + row;
            }
        }
        Self(w, s)
    }
    fn of(&self, [x0, y0, x1, y1]: [usize; 4]) -> f64 {
        let at = |x, y| self.1[y * self.0 + x];
        at(x1, y1) + at(x0, y0) - at(x1, y0) - at(x0, y1)
    }
}

/// Hot places in a picture of temperatures, hottest first.
pub fn find(p: &Plane, set: &Settings) -> Vec<Spot> {
    /// Surroundings reach this far, without the nearest pixels.
    const RING: usize = 24;
    const CORE: usize = 6;
    let sums = Sums::new(p);
    let around = |x: usize, y: usize| {
        let boxed = |r: usize| {
            let (x1, y1) = ((x + r + 1).min(p.width), (y + r + 1).min(p.height));
            [x.saturating_sub(r), y.saturating_sub(r), x1, y1]
        };
        let size = |b: [usize; 4]| ((b[2] - b[0]) * (b[3] - b[1])) as f64;
        let (big, core) = (boxed(RING), boxed(CORE));
        let n = size(big) - size(core);
        (n > 0.0).then(|| ((sums.of(big) - sums.of(core)) / n) as f32)
    };
    let mut hot: Vec<bool> = Vec::with_capacity(p.cells.len());
    for y in 0..p.height {
        for x in 0..p.width {
            let t = p.at(x, y);
            let stands_out = || around(x, y).is_some_and(|a| t - a >= set.over);
            hot.push(t >= set.hot || (t >= set.least && stands_out()));
        }
    }
    // Join neighbours into one place.
    let mut out = Vec::new();
    for start in 0..hot.len() {
        if !hot[start] {
            continue;
        }
        hot[start] = false;
        let (mut todo, mut n) = (VecDeque::from([start]), 0);
        let (mut lo, mut hi) = ([usize::MAX; 2], [0; 2]);
        let mut top = f32::MIN;
        while let Some(i) = todo.pop_front() {
            let (x, y) = (i % p.width, i / p.width);
            n += 1;
            top = top.max(p.cells[i]);
            (lo[0], lo[1]) = (lo[0].min(x), lo[1].min(y));
            (hi[0], hi[1]) = (hi[0].max(x), hi[1].max(y));
            for ny in y.saturating_sub(1)..=(y + 1).min(p.height - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(p.width - 1) {
                    let j = ny * p.width + nx;
                    if hot[j] {
                        hot[j] = false;
                        todo.push_back(j);
                    }
                }
            }
        }
        if n >= set.pixels {
            let (w, h) = (p.width as f32, p.height as f32);
            out.push(Spot {
                area: [
                    lo[0] as f32 / w,
                    lo[1] as f32 / h,
                    (hi[0] + 1) as f32 / w,
                    (hi[1] + 1) as f32 / h,
                ],
                score: top,
            });
        }
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SET: Settings = Settings {
        scale: [-20.0, 550.0],
        hot: 150.0,
        over: 35.0,
        least: 60.0,
        pixels: 2,
    };
    /// A hillside of 25 degrees with hot rectangles on it.
    fn scene(spots: &[(usize, usize, usize, f32)]) -> Plane {
        let mut p = Plane::new(160, 120, vec![25.0; 160 * 120]).unwrap();
        for (x, y, n, t) in spots {
            for i in 0..n * n {
                p.cells[(y + i / n) * 160 + x + i % n] = *t;
            }
        }
        p
    }

    #[test]
    fn a_fire_is_found_and_measured() {
        let s = find(&scene(&[(40, 60, 3, 300.0), (100, 30, 2, 600.0)]), &SET);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].score, s[1].score), (600.0, 300.0));
        assert_eq!(s[1].area, [0.25, 0.5, 43.0 / 160.0, 63.0 / 120.0]);
    }
    #[test]
    fn a_far_fire_stands_out_though_it_looks_cool() {
        assert_eq!(find(&scene(&[(40, 60, 2, 70.0)]), &SET).len(), 1);
        assert!(find(&scene(&[(40, 60, 2, 59.0)]), &SET).is_empty());
        assert!(
            find(&scene(&[(40, 60, 1, 90.0)]), &SET).is_empty(),
            "one pixel"
        );
    }
    #[test]
    fn a_hillside_in_the_summer_sun_is_no_fire() {
        // Rock at 65 degrees over a wide area, with a gentle slope in warmth.
        let mut p = scene(&[]);
        for (i, v) in p.cells.iter_mut().enumerate() {
            *v = 45.0 + (i / 160) as f32 * 0.2;
        }
        assert!(find(&p, &SET).is_empty());
    }
    #[test]
    fn places_that_touch_are_one_and_edges_are_safe() {
        let s = find(
            &scene(&[(0, 0, 2, 200.0), (2, 2, 2, 200.0), (158, 118, 2, 200.0)]),
            &SET,
        );
        assert_eq!(s.len(), 2);
    }
    #[test]
    fn values_become_degrees() {
        let p = SET.degrees(Plane::new(2, 1, vec![0.0, 1.0]).unwrap());
        assert_eq!(p.cells, [-20.0, 550.0]);
        for bad in [
            Settings {
                scale: [5.0, 5.0],
                ..SET
            },
            Settings {
                least: 700.0,
                ..SET
            },
            Settings {
                over: f32::NAN,
                ..SET
            },
        ] {
            assert!(!bad.is_valid());
        }
    }
}
