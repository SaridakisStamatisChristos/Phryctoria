//! Cameras that look for smoke, heat and high water.
//!
//! A camera never warns the public. What it sees becomes a detection for the
//! operator, who looks at the picture, and for 112. Nothing here opens a socket
//! or a file: `grab` fetches the pictures.

#[cfg(feature = "server")]
pub mod grab;
pub mod heat;
pub mod place;
#[cfg(feature = "server")]
pub mod smoke;
pub mod water;

use crate::{
    sensors::SensorError,
    wire::{unhex, Position},
    Time,
};
use place::Aim;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// What a camera looks for.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Task {
    /// Smoke, on an ordinary camera in daylight.
    Smoke {
        #[serde(default = "sure_enough")]
        min_score: f32,
    },
    /// Fire, on a thermal camera with a fixed temperature scale.
    Heat(heat::Settings),
    /// The water's edge on a wall or a bridge pier.
    Water(water::Gauge),
}
fn sure_enough() -> f32 {
    0.3
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Camera {
    pub id: String,
    pub name: String,
    /// Anything ffmpeg opens: an RTSP or HTTP address, a device or a file.
    pub source: String,
    /// Latitude and longitude in degrees.
    pub at: [f64; 2],
    #[serde(default)]
    pub aim: Aim,
    #[serde(default = "half_minute")]
    pub every_s: u32,
    /// Parts of the picture to ignore, such as a chimney: left, top, right and
    /// bottom as shares of its width and height.
    #[serde(default)]
    pub ignore: Vec<Area>,
    pub look_for: Task,
}
fn half_minute() -> u32 {
    30
}

/// Left, top, right, bottom, as shares of the picture.
pub type Area = [f32; 4];

/// Something in one picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub area: Area,
    /// How sure the model is, or the highest temperature.
    pub score: f32,
}

/// Read and check a list of cameras.
pub fn load(json: &str) -> Result<Vec<Camera>, SensorError> {
    let list: Vec<Camera> = serde_json::from_str(json)?;
    for (i, c) in list.iter().enumerate() {
        let bad = |why| Err(SensorError::Config(c.name.clone(), why));
        if list[..i].iter().any(|o| o.id == c.id) {
            return bad("the id is listed twice");
        }
        if Position::from_degrees(c.at[0], c.at[1]).is_none() {
            return bad("the position is not a place");
        }
        if !(5..=3600).contains(&c.every_s) {
            return bad("every_s must be 5 to 3600");
        }
        if c.source.is_empty() || c.source.starts_with('-') {
            return bad("the source is not an address");
        }
        let in_order =
            |a: &Area| a.iter().all(|v| (0.0..=1.0).contains(v)) && a[0] < a[2] && a[1] < a[3];
        if !c.ignore.iter().all(in_order) {
            return bad("an area to ignore needs left, top, right, bottom from 0 to 1");
        }
        let water = matches!(c.look_for, Task::Water(_));
        if !water && !c.aim.is_valid() {
            return bad("aim needs facing 0 to 360, view 1 to 120 and tilt -89 to 89 degrees");
        }
        match &c.look_for {
            Task::Smoke { min_score } if !(0.05..=0.95).contains(min_score) => {
                return bad("min_score must be 0.05 to 0.95");
            }
            Task::Heat(h) if !h.is_valid() => {
                return bad("the thermal scale and limits must rise");
            }
            Task::Water(g) if !g.is_valid() => {
                return bad("the two marks must be apart, in the picture, and differ in level");
            }
            Task::Water(g) if unhex(&g.sensor).is_none_or(|b| b.len() != 8) => {
                return bad("the sensor must be 16 hex digits");
            }
            _ => {}
        }
    }
    Ok(list)
}

/// One grey picture, or one of temperatures.
#[derive(Debug, Clone, PartialEq)]
pub struct Plane {
    pub width: usize,
    pub height: usize,
    /// Row by row from the top.
    pub cells: Vec<f32>,
}
impl Plane {
    pub fn new(width: usize, height: usize, cells: Vec<f32>) -> Option<Self> {
        (width > 0 && height > 0 && cells.len() == width * height).then_some(Self {
            width,
            height,
            cells,
        })
    }
    pub fn at(&self, x: usize, y: usize) -> f32 {
        self.cells[y * self.width + x]
    }
}

fn near(a: &Area, b: &Area) -> bool {
    /// Smoke drifts this far between two pictures, as a share of the picture.
    const DRIFT: f32 = 0.02;
    (0..2).all(|i| a[i] - DRIFT < b[i + 2] && b[i] - DRIFT < a[i + 2])
}

struct Trail {
    area: Area,
    seen: VecDeque<bool>,
}

/// Asks for the same thing in the same place in three of five pictures. A cloud's
/// shadow, a bird or a passing car does not last.
#[derive(Default)]
pub struct Persistence(Vec<Trail>);

impl Persistence {
    pub const NEEDED: usize = 3;
    pub const OF: usize = 5;

    /// Spots that have lasted.
    pub fn next(&mut self, spots: &[Spot], ignore: &[Area]) -> Vec<Spot> {
        for t in &mut self.0 {
            t.seen.push_back(false);
            if t.seen.len() > Self::OF {
                t.seen.pop_front();
            }
        }
        let inside = |a: &Area, b: &Area| {
            // By its middle, as boxes waver at their edges.
            let (x, y) = ((a[0] + a[2]) / 2.0, (a[1] + a[3]) / 2.0);
            x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3]
        };
        let mut lasting = Vec::new();
        for s in spots {
            if ignore.iter().any(|i| inside(&s.area, i)) {
                continue;
            }
            let known = self.0.iter().position(|t| near(&t.area, &s.area));
            let at = known.unwrap_or_else(|| {
                self.0.push(Trail {
                    area: s.area,
                    seen: VecDeque::from([false]),
                });
                self.0.len() - 1
            });
            let t = &mut self.0[at];
            t.area = s.area;
            let first = t.seen.back() != Some(&true);
            if let Some(last) = t.seen.back_mut() {
                *last = true;
            }
            if first && t.seen.iter().filter(|s| **s).count() >= Self::NEEDED {
                lasting.push(*s);
            }
        }
        self.0.retain(|t| t.seen.contains(&true));
        lasting
    }
}

/// What the console shows of a camera.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub id: String,
    pub name: String,
    pub position: Option<Position>,
    pub kind: &'static str,
    /// Last picture that arrived.
    pub heard: Option<Time>,
    pub every_s: u32,
    pub fault: Option<String>,
}
impl Status {
    pub fn new(c: &Camera) -> Self {
        Self {
            id: c.id.clone(),
            name: c.name.clone(),
            position: Position::from_degrees(c.at[0], c.at[1]),
            kind: match c.look_for {
                Task::Smoke { .. } => "smoke",
                Task::Heat(_) => "heat",
                Task::Water(_) => "water",
            },
            heard: None,
            every_s: c.every_s,
            fault: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"[
      {"id": "a", "name": "A", "source": "rtsp://10.0.0.5/1", "at": [38.0, 23.9],
       "aim": {"facing": 240, "view": 60}, "look_for": {"kind": "smoke"}},
      {"id": "b", "name": "B", "source": "b.mp4", "at": [38.0, 23.9], "aim": {"facing": 10, "view": 40},
       "look_for": {"kind": "heat", "scale": [-20, 550]}},
      {"id": "c", "name": "C", "source": "c.mp4", "at": [38.0, 23.9], "every_s": 60,
       "look_for": {"kind": "water", "sensor": "a840410000000011", "field": "level", "marks": [[0.5, 0.9, 0], [0.5, 0.2, 3]]}}
    ]"#;

    #[test]
    fn a_list_is_read_and_checked() {
        assert_eq!(load(LIST).unwrap().len(), 3);
        for (good, bad) in [
            ("\"id\": \"b\"", "\"id\": \"a\""),
            (
                "[38.0, 23.9],\n       \"aim\": {\"facing\": 240",
                "[98.0, 23.9],\n       \"aim\": {\"facing\": 240",
            ),
            ("\"every_s\": 60", "\"every_s\": 1"),
            ("\"rtsp://10.0.0.5/1\"", "\"-y\""),
            ("\"view\": 60", "\"view\": 300"),
            ("[-20, 550]", "[550, -20]"),
            ("a840410000000011", "a84"),
            ("[0.5, 0.2, 3]", "[0.5, 0.2, 0]"),
            (
                "{\"kind\": \"smoke\"}",
                "{\"kind\": \"smoke\", \"min_score\": 1}",
            ),
        ] {
            assert!(LIST.contains(good), "{good}");
            assert!(load(&LIST.replacen(good, bad, 1)).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_example_list_is_sound() {
        let list = load(include_str!("../../deploy/cameras.example.json")).unwrap();
        assert_eq!(list.len(), 3);
    }

    fn spot(x: f32) -> Spot {
        Spot {
            area: [x, 0.5, x + 0.05, 0.55],
            score: 0.5,
        }
    }

    #[test]
    fn three_pictures_of_five_must_agree() {
        let mut p = Persistence::default();
        assert!(p.next(&[spot(0.1)], &[]).is_empty());
        assert!(p.next(&[spot(0.11)], &[]).is_empty());
        assert!(p.next(&[], &[]).is_empty());
        assert!(p.next(&[spot(0.6)], &[]).is_empty(), "elsewhere");
        assert_eq!(p.next(&[spot(0.12)], &[]), [spot(0.12)]);
        // The first two fall out of the five.
        assert!(p.next(&[], &[]).is_empty());
        assert!(p.next(&[spot(0.12)], &[]).is_empty());
    }
    #[test]
    fn two_boxes_in_one_picture_count_once() {
        let mut p = Persistence::default();
        assert!(p.next(&[spot(0.1), spot(0.12), spot(0.11)], &[]).is_empty());
    }
    #[test]
    fn ignored_areas_stay_quiet() {
        let mut p = Persistence::default();
        for _ in 0..9 {
            assert!(p.next(&[spot(0.1)], &[[0.0, 0.4, 0.2, 0.6]]).is_empty());
        }
    }
}
