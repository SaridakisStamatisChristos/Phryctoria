//! From a point in a picture to a place on the map.

use super::Area;
use crate::{region::Region, wire::Position};
use serde::{Deserialize, Serialize};

/// Farthest place a camera is believed to see, in metres.
const FAR: f64 = 40_000.0;
/// A place less certain than this says nothing that a direction does not.
const VAGUE: f64 = 4_000.0;
/// How well the camera's direction is known, in degrees, sideways and up.
const SIDE: f64 = 0.5;
const UP: f64 = 0.2;

/// How a fixed camera stands. Angles are in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Aim {
    /// Compass direction of the middle of the picture, from true north.
    pub facing: f64,
    /// Width of the view.
    pub view: f64,
    /// Above the horizon; below it is negative.
    #[serde(default)]
    pub tilt: f64,
    /// Height of the camera above the ground, in metres.
    #[serde(default = "ten")]
    pub mast_m: f64,
}
fn ten() -> f64 {
    10.0
}

/// A line of sight: compass direction and height above the horizon, in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub bearing: f64,
    pub up: f64,
}

impl Aim {
    pub fn is_valid(&self) -> bool {
        (0.0..=360.0).contains(&self.facing)
            && (1.0..=120.0).contains(&self.view)
            && (-89.0..=89.0).contains(&self.tilt)
            && (0.0..=500.0).contains(&self.mast_m)
    }
    /// The line of sight through a point of the picture, given as shares of its
    /// width and height. `shape` is width divided by height.
    pub fn ray(&self, x: f64, y: f64, shape: f64) -> Ray {
        let half = (self.view.to_radians() / 2.0).tan();
        let right = (2.0 * x - 1.0) * half;
        let down = (2.0 * y - 1.0) * half / shape;
        let (sin, cos) = self.tilt.to_radians().sin_cos();
        let (ahead, high) = (cos + down * sin, sin - down * cos);
        Ray {
            bearing: (self.facing + right.atan2(ahead).to_degrees()).rem_euclid(360.0),
            up: high.atan2(right.hypot(ahead)).to_degrees(),
        }
    }
    /// The foot of something in the picture, where a fire's smoke rises.
    pub fn foot(&self, a: &Area, shape: f64) -> Ray {
        let middle = f64::from(a[0] + a[2]) / 2.0;
        self.ray(middle, f64::from(a[3]), shape)
    }
}

/// A place and how far off it may be, in metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fix {
    pub at: Position,
    pub within_m: f64,
}

/// Smallest angle between two compass directions.
pub fn apart(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// Compass direction from one place to another, in degrees.
pub fn bearing(from: Position, to: Position) -> f64 {
    let [e, n] = offset(from, to);
    e.atan2(n).to_degrees().rem_euclid(360.0)
}
/// Metres east and north.
fn offset(from: Position, to: Position) -> [f64; 2] {
    let across = (f64::from(from.lat_e6) * 1e-6).to_radians().cos();
    [
        f64::from(to.lon_e6 - from.lon_e6) * 0.111_320 * across,
        f64::from(to.lat_e6 - from.lat_e6) * 0.111_320,
    ]
}
fn moved(from: Position, [e, n]: [f64; 2]) -> Option<Position> {
    let lat = f64::from(from.lat_e6) * 1e-6;
    Position::from_degrees(
        lat + n / 111_320.0,
        f64::from(from.lon_e6) * 1e-6 + e / (111_320.0 * lat.to_radians().cos()),
    )
}

/// Height of the ground, blended between the middles of four cells.
fn ground(r: &Region, m: [f64; 2]) -> Option<f64> {
    let g = &r.grid;
    let [w, h] = g.cell_m();
    let (x, y) = (m[0] / w - 0.5, m[1] / h - 0.5);
    let inside = x >= 0.0 && y >= 0.0 && x < (g.cols - 1) as f64 && y < (g.rows - 1) as f64;
    if !inside {
        return None;
    }
    let (c, l) = (x as usize, y as usize);
    let (fx, fy) = (x.fract(), y.fract());
    let v = |c: usize, l: usize| f64::from(r.height[l * g.cols + c]);
    let low = v(c, l) * (1.0 - fx) + v(c + 1, l) * fx;
    let top = v(c, l + 1) * (1.0 - fx) + v(c + 1, l + 1) * fx;
    Some(low * (1.0 - fy) + top * fy)
}

/// How far along the line of sight the ground is, in metres.
fn reach(r: &Region, from: [f64; 2], eye: f64, ray: Ray) -> Option<f64> {
    /// The earth curves away, and the air bends light after it.
    const EARTH: f64 = 2.0 * 6_371_000.0 / 0.87;
    let (sin, cos) = ray.bearing.to_radians().sin_cos();
    let climb = ray.up.to_radians().tan();
    let cell = r.grid.cell_m();
    let step = cell[0].min(cell[1]) / 2.0;
    let gap = |d: f64| {
        let here = ground(r, [from[0] + d * sin, from[1] + d * cos])?;
        Some(eye + d * climb + d * d / EARTH - here)
    };
    let mut before = 0.0;
    for i in 1..(FAR / step) as usize {
        let d = i as f64 * step;
        // Off the map: what lies there is unknown.
        let g = gap(d)?;
        if g <= 0.0 {
            // Halfway steps find the crossing more exactly.
            let (mut lo, mut hi) = (before, d);
            for _ in 0..12 {
                let mid = (lo + hi) / 2.0;
                if gap(mid)? <= 0.0 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            return Some(hi);
        }
        before = d;
    }
    None
}

/// Where a line of sight meets the ground. None if it passes over every hill on
/// the map, or if the place would be too vague to be of use.
pub fn on_ground(r: &Region, camera: Position, mast_m: f64, ray: Ray) -> Option<Fix> {
    let from = r.grid.metres(camera);
    let eye = ground(r, from)? + mast_m;
    let d = reach(r, from, eye, ray)?;
    let other = |up| reach(r, from, eye, Ray { up, ..ray });
    // Aim a little lower and higher, and see how far the place jumps.
    let near = other(ray.up - UP)?;
    let far = other(ray.up + UP).unwrap_or(FAR);
    let cell = r.grid.cell_m();
    let along = (far - d).max(d - near);
    let side = d * SIDE.to_radians().tan();
    let within_m = along.hypot(side).max(cell[0].max(cell[1]));
    if within_m > VAGUE {
        return None;
    }
    let (sin, cos) = ray.bearing.to_radians().sin_cos();
    let at = r.grid.position([from[0] + d * sin, from[1] + d * cos])?;
    Some(Fix { at, within_m })
}

/// Where two lines of sight cross, if they do so in front of both cameras.
pub fn crossing(a: (Position, f64), b: (Position, f64)) -> Option<Fix> {
    let way = |deg: f64| {
        let (s, c) = deg.to_radians().sin_cos();
        [s, c]
    };
    let (u, v, w) = (way(a.1), way(b.1), offset(a.0, b.0));
    let sin = u[0] * v[1] - u[1] * v[0];
    // Nearly along one line, the crossing could be anywhere.
    if sin.abs() < 5f64.to_radians().sin() {
        return None;
    }
    let s = (w[0] * v[1] - w[1] * v[0]) / sin;
    let t = (w[0] * u[1] - w[1] * u[0]) / sin;
    let far = s.max(t);
    if s <= 0.0 || t <= 0.0 || far > FAR {
        return None;
    }
    let within_m = (far * SIDE.to_radians().tan() / sin.abs()).max(50.0);
    let at = moved(a.0, [u[0] * s, u[1] * s])?;
    (within_m <= VAGUE).then_some(Fix { at, within_m })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::{Fuel, Grid};

    fn pos(lat: f64, lon: f64) -> Position {
        Position::from_degrees(lat, lon).unwrap()
    }
    const AIM: Aim = Aim {
        facing: 350.0,
        view: 60.0,
        tilt: 0.0,
        mast_m: 10.0,
    };
    fn close(a: f64, b: f64, by: f64) {
        assert!((a - b).abs() <= by, "{a} is not {b}");
    }

    #[test]
    fn the_edges_of_the_view_point_where_they_should() {
        let mid = AIM.ray(0.5, 0.5, 1.5);
        close(mid.bearing, 350.0, 1e-9);
        close(mid.up, 0.0, 1e-9);
        close(AIM.ray(0.0, 0.5, 1.5).bearing, 320.0, 1e-9);
        close(AIM.ray(1.0, 0.5, 1.5).bearing, 20.0, 1e-9);
        // Square picture: as high as it is wide.
        close(AIM.ray(0.5, 0.0, 1.0).up, 30.0, 1e-9);
        let down = Aim { tilt: -20.0, ..AIM };
        close(down.ray(0.5, 0.5, 1.0).up, -20.0, 1e-9);
        close(down.ray(0.5, 1.0, 1.0).up, -50.0, 1e-9);
    }
    #[test]
    fn directions_wrap_round_north() {
        close(apart(359.0, 2.0), 3.0, 1e-9);
        close(apart(10.0, 200.0), 170.0, 1e-9);
        close(bearing(pos(38.0, 23.0), pos(39.0, 23.0)), 0.0, 1e-6);
        close(bearing(pos(38.0, 23.0), pos(38.0, 22.0)), 270.0, 1e-6);
    }

    /// 200 by 200 cells of 50 m, with a wall of a hill in the north.
    fn hill() -> Region {
        let step = 50.0 / 111_320.0;
        let grid = Grid {
            cols: 200,
            rows: 200,
            step: [step, step / 38f64.to_radians().cos()],
            corner: [37.95, 23.9],
        };
        let height = |r: usize| (r as f32 - 100.0).max(0.0) * 25.0;
        Region {
            name: "hill".into(),
            grid,
            height: (0..40_000).map(|i| height(i / 200)).collect(),
            fuel: vec![Fuel::Forest; 40_000],
            places: vec![],
            wind: vec![],
            hills: false,
            river: None,
        }
    }

    #[test]
    fn a_slope_gives_the_place_of_a_fire() {
        let r = hill();
        let from = r.grid.position([5_000.0, 1_000.0]).unwrap();
        // The slope rises one in two from 5,025 m north; the eye is at 20 m.
        let ray = Ray {
            bearing: 0.0,
            up: 5.0,
        };
        let f = on_ground(&r, from, 20.0, ray).unwrap();
        let m = r.grid.metres(f.at);
        let t = 5f64.to_radians().tan();
        let d = (4_025.0 * 0.5 + 20.0) / (0.5 - t);
        close(m[1], 1_000.0 + d, 15.0);
        close(m[0], 5_000.0, 15.0);
        assert!(f.within_m < 120.0, "{}", f.within_m);
    }
    #[test]
    fn no_ground_no_place() {
        let r = hill();
        let from = r.grid.position([5_000.0, 1_000.0]).unwrap();
        let look = |bearing, up| on_ground(&r, from, 20.0, Ray { bearing, up });
        assert_eq!(look(0.0, 40.0), None, "over the hill");
        // Flat ground close to the horizon: the place could be anywhere.
        assert_eq!(look(90.0, -0.25), None);
        let near = look(90.0, -5.0).unwrap();
        close(
            near.at.distance_m(from),
            20.0 / 5f64.to_radians().tan(),
            5.0,
        );
        let outside = pos(30.0, 20.0);
        assert_eq!(
            on_ground(
                &r,
                outside,
                20.0,
                Ray {
                    bearing: 0.0,
                    up: 0.0
                }
            ),
            None
        );
    }

    #[test]
    fn two_directions_cross_at_the_fire() {
        let (a, b, fire) = (pos(38.0, 23.9), pos(38.02, 24.0), pos(38.06, 23.94));
        let f = crossing((a, bearing(a, fire)), (b, bearing(b, fire))).unwrap();
        assert!(f.at.distance_m(fire) < 30.0);
        assert!(f.within_m < 200.0);
        // Behind a camera, or nearly along one line.
        assert_eq!(crossing((a, bearing(fire, a)), (b, bearing(b, fire))), None);
        assert_eq!(crossing((a, 10.0), (b, 12.0)), None);
    }
}
