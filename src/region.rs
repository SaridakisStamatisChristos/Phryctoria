//! The ground a unit stands on: heights, fuel, the river and the places where
//! people are. Read from a small JSON file beside two ESRI ASCII grids, a format
//! every mapping program can write.

use crate::wire::Position;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const M_PER_DEGREE: f64 = 111_320.0;

/// A regular grid. Row 0 is the southern edge, column 0 the western one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    /// Size of a cell in degrees.
    pub step: [f64; 2],
    /// Latitude and longitude of the south-west corner.
    pub corner: [f64; 2],
}

impl Grid {
    pub fn len(&self) -> usize {
        self.cols * self.rows
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Cell width and height in metres.
    pub fn cell_m(&self) -> [f64; 2] {
        let mid = self.corner[0] + self.step[0] * self.rows as f64 / 2.0;
        [
            self.step[1] * M_PER_DEGREE * mid.to_radians().cos(),
            self.step[0] * M_PER_DEGREE,
        ]
    }
    /// Metres east and north of the south-west corner.
    pub fn metres(&self, p: Position) -> [f64; 2] {
        let [w, h] = self.cell_m();
        [
            (f64::from(p.lon_e6) * 1e-6 - self.corner[1]) / self.step[1] * w,
            (f64::from(p.lat_e6) * 1e-6 - self.corner[0]) / self.step[0] * h,
        ]
    }
    pub fn position(&self, m: [f64; 2]) -> Option<Position> {
        let [w, h] = self.cell_m();
        Position::from_degrees(
            self.corner[0] + m[1] / h * self.step[0],
            self.corner[1] + m[0] / w * self.step[1],
        )
    }
    pub fn cell(&self, m: [f64; 2]) -> Option<usize> {
        let [w, h] = self.cell_m();
        let (c, r) = ((m[0] / w).floor(), (m[1] / h).floor());
        let inside = c >= 0.0 && r >= 0.0 && c < self.cols as f64 && r < self.rows as f64;
        inside.then(|| r as usize * self.cols + c as usize)
    }
    /// The middle of a cell, in metres.
    pub fn middle(&self, cell: usize) -> [f64; 2] {
        let [w, h] = self.cell_m();
        [
            ((cell % self.cols) as f64 + 0.5) * w,
            ((cell / self.cols) as f64 + 0.5) * h,
        ]
    }
    /// The cell `dx` columns and `dy` rows away, if it is on the map.
    pub fn step_from(&self, cell: usize, dx: i32, dy: i32) -> Option<usize> {
        let c = (cell % self.cols).checked_add_signed(dx as isize)?;
        let r = (cell / self.cols).checked_add_signed(dy as isize)?;
        (c < self.cols && r < self.rows).then_some(r * self.cols + c)
    }
    /// Cells whose middle lies within `radius` metres.
    pub fn around(&self, at: [f64; 2], radius: f64) -> Vec<usize> {
        let [w, h] = self.cell_m();
        let span = |v: f64, size: f64, n: usize| {
            let lo = ((v - radius) / size).floor().clamp(0.0, n as f64) as usize;
            let hi = ((v + radius) / size).ceil().clamp(0.0, n as f64) as usize;
            lo..hi
        };
        let mut out = Vec::new();
        for r in span(at[1], h, self.rows) {
            for c in span(at[0], w, self.cols) {
                let cell = r * self.cols + c;
                if distance(self.middle(cell), at) <= radius {
                    out.push(cell);
                }
            }
        }
        out
    }
    /// Chosen cells as `[row, first column, last column]`, a compact outline.
    pub fn runs(&self, chosen: impl Fn(usize) -> bool) -> Vec<[u16; 3]> {
        let mut out: Vec<[u16; 3]> = Vec::new();
        for cell in (0..self.len()).filter(|c| chosen(*c)) {
            let (r, c) = ((cell / self.cols) as u16, (cell % self.cols) as u16);
            match out.last_mut() {
                Some(l) if l[0] == r && l[2] + 1 == c => l[2] = c,
                _ => out.push([r, c, c]),
            }
        }
        out
    }
}

pub fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// What can burn in a cell. The numbers are the codes in the fuel grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[repr(u8)]
pub enum Fuel {
    /// Water, rock, roads and built-up ground.
    None = 0,
    Shrub = 1,
    Forest = 2,
    Farmland = 3,
    Grass = 4,
}
impl Fuel {
    fn from_code(n: f64) -> Option<Self> {
        [
            Self::None,
            Self::Shrub,
            Self::Forest,
            Self::Farmland,
            Self::Grass,
        ]
        .into_iter()
        .find(|f| f64::from(*f as u8) == n)
    }
    /// Spread compared with forest and shrubland, for which the 10% rule was
    /// measured. The other values are assumptions to set from local experience.
    pub fn factor(self) -> f64 {
        match self {
            Self::None => 0.0,
            Self::Shrub | Self::Forest => 1.0,
            Self::Farmland => 0.4,
            Self::Grass => 1.2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub name: String,
    pub at: [f64; 2],
    pub people: u32,
    #[serde(default = "default_radius")]
    pub radius_m: f64,
}
fn default_radius() -> f64 {
    250.0
}

/// Which sensor fields carry the wind.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindSource {
    pub sensor: String,
    /// Ten-minute mean at 10 m, in m/s.
    pub speed: String,
    /// Where the wind comes from, in degrees clockwise from north.
    pub from: String,
    /// Where the station stands. Without it, its wind counts everywhere alike and
    /// the hills around it are not taken into account.
    #[serde(default)]
    pub at: Option<[f64; 2]>,
}
/// Region files of before version 0.10 name a single station.
#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMore {
    One(WindSource),
    More(Vec<WindSource>),
}
fn one_or_more<'a, D: serde::Deserializer<'a>>(d: D) -> Result<Vec<WindSource>, D::Error> {
    Ok(match Option::<OneOrMore>::deserialize(d)? {
        None => Vec::new(),
        Some(OneOrMore::One(w)) => vec![w],
        Some(OneOrMore::More(w)) => w,
    })
}

/// A point on the river, from the top down.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiverPoint {
    pub at: [f64; 2],
    /// Height of the bed, in metres.
    pub bed: f64,
    pub width: f64,
    /// From the bed up to where the river leaves its channel.
    pub bank: f64,
    /// Width of the flood plain.
    pub plain: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inflow {
    /// Where it joins, in metres from the top of the river.
    pub joins_m: f64,
    pub area_km2: f64,
    /// Longest way water travels, and how far it falls on the way.
    pub length_m: f64,
    pub drop_m: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gauge {
    pub sensor: String,
    pub field: String,
    pub along_m: f64,
    /// The sensor's height above the bed. It looks down at the water.
    pub above_bed: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RainSource {
    pub sensor: String,
    /// Rain rate in mm/h.
    pub field: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiverFile {
    pub path: Vec<RiverPoint>,
    /// Manning roughness of the channel and of the flood plain.
    pub roughness: [f64; 2],
    pub inflows: Vec<Inflow>,
    pub gauges: Vec<Gauge>,
    pub rain: Vec<RainSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionFile {
    pub name: String,
    pub height: String,
    pub fuel: String,
    pub places: Vec<Place>,
    /// One weather station or a list of them. They may stand outside the map.
    #[serde(default, deserialize_with = "one_or_more")]
    pub wind: Vec<WindSource>,
    /// Work out how the hills change the wind.
    #[serde(default = "yes")]
    pub hills: bool,
    #[serde(default)]
    pub river: Option<RiverFile>,
}

fn yes() -> bool {
    true
}

/// The river cut into equal reaches.
#[derive(Debug, Clone)]
pub struct Reach {
    pub at: [f64; 2],
    pub bed: f64,
    pub slope: f64,
    pub width: f64,
    pub bank: f64,
    pub plain: f64,
}
#[derive(Debug, Clone)]
pub struct River {
    pub file: RiverFile,
    pub reaches: Vec<Reach>,
    pub reach_m: f64,
    /// For each cell, its reach and its height above that reach's bed.
    pub near: Vec<(u16, f32)>,
}
impl River {
    const REACH_M: f64 = 250.0;
    pub fn reach_at(&self, along_m: f64) -> usize {
        ((along_m / self.reach_m).max(0.0) as usize).min(self.reaches.len() - 1)
    }
}

pub struct Region {
    pub name: String,
    pub grid: Grid,
    pub height: Vec<f32>,
    pub fuel: Vec<Fuel>,
    pub places: Vec<Place>,
    pub wind: Vec<WindSource>,
    pub hills: bool,
    pub river: Option<River>,
}

#[derive(Debug, thiserror::Error)]
pub enum RegionError {
    #[error("region file: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}: {1}")]
    File(String, std::io::Error),
    #[error("{0}: {1}")]
    Grid(String, &'static str),
    #[error("region: {0}")]
    Content(&'static str),
}

fn read_grid(name: &str, text: &str) -> Result<(Grid, Vec<f64>), RegionError> {
    let bad = |why| RegionError::Grid(name.to_owned(), why);
    let mut words = text.split_ascii_whitespace().peekable();
    let mut head = std::collections::HashMap::new();
    while words
        .peek()
        .is_some_and(|w| w.starts_with(|c: char| c.is_ascii_alphabetic()))
    {
        let key = words.next().unwrap_or_default().to_ascii_lowercase();
        let value: f64 = words
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| bad("the header is damaged"))?;
        head.insert(key, value);
    }
    let get = |k: &str| head.get(k).copied();
    let need = |k: &str| get(k).ok_or_else(|| bad("the header is incomplete"));
    let (cols, rows) = (need("ncols")?, need("nrows")?);
    if !(8.0..=4000.0).contains(&cols) || !(8.0..=4000.0).contains(&rows) {
        return Err(bad("the grid must have 8 to 4000 rows and columns"));
    }
    // Some programs write one size for both directions, others one for each.
    let dx = get("cellsize")
        .or(get("dx"))
        .ok_or_else(|| bad("no cell size"))?;
    let dy = get("cellsize")
        .or(get("dy"))
        .ok_or_else(|| bad("no cell size"))?;
    if !(1e-5..0.1).contains(&dx) || !(1e-5..0.1).contains(&dy) {
        return Err(bad("the cell size must be in degrees of WGS 84"));
    }
    let corner = match (
        get("yllcorner"),
        get("xllcorner"),
        get("yllcenter"),
        get("xllcenter"),
    ) {
        (Some(y), Some(x), ..) => [y, x],
        (_, _, Some(y), Some(x)) => [y - dy / 2.0, x - dx / 2.0],
        _ => return Err(bad("the header is incomplete")),
    };
    let grid = Grid {
        cols: cols as usize,
        rows: rows as usize,
        step: [dy, dx],
        corner,
    };
    let empty = get("nodata_value");
    let north_first = words
        .map(|w| {
            w.parse::<f64>()
                .map(|v| if Some(v) == empty { 0.0 } else { v })
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| bad("a value is not a number"))?;
    if north_first.len() != grid.len() || north_first.iter().any(|v| !v.is_finite()) {
        return Err(bad("the number of values does not match the header"));
    }
    let south_first = north_first
        .chunks(grid.cols)
        .rev()
        .flatten()
        .copied()
        .collect();
    Ok((grid, south_first))
}

/// Write a grid the way mapping programs expect it, north first.
pub fn write_grid(g: &Grid, value: impl Fn(usize) -> String) -> String {
    let mut s = format!(
        "ncols {}\nnrows {}\nxllcorner {}\nyllcorner {}\ndx {}\ndy {}\n",
        g.cols, g.rows, g.corner[1], g.corner[0], g.step[1], g.step[0]
    );
    for r in (0..g.rows).rev() {
        let row: Vec<String> = (0..g.cols).map(|c| value(r * g.cols + c)).collect();
        s.push_str(&row.join(" "));
        s.push('\n');
    }
    s
}

impl Region {
    /// Read a region file and the grids beside it.
    pub fn load(path: &std::path::Path) -> Result<Self, RegionError> {
        let read = |p: &std::path::Path| {
            std::fs::read_to_string(p).map_err(|e| RegionError::File(p.display().to_string(), e))
        };
        let file: RegionFile = serde_json::from_str(&read(path)?)?;
        let beside = |name: &str| read(&path.with_file_name(name));
        let (grid, height) = read_grid(&file.height, &beside(&file.height)?)?;
        let (other, codes) = read_grid(&file.fuel, &beside(&file.fuel)?)?;
        if grid != other {
            return Err(RegionError::Content(
                "the height and fuel grids must cover the same cells",
            ));
        }
        let fuel = codes
            .into_iter()
            .map(Fuel::from_code)
            .collect::<Option<Vec<_>>>()
            .ok_or(RegionError::Content("the fuel grid holds an unknown code"))?;
        Self::new(
            file,
            grid,
            height.into_iter().map(|h| h as f32).collect(),
            fuel,
        )
    }

    pub fn new(
        file: RegionFile,
        grid: Grid,
        height: Vec<f32>,
        fuel: Vec<Fuel>,
    ) -> Result<Self, RegionError> {
        let bad = |why| Err(RegionError::Content(why));
        if height.len() != grid.len() || fuel.len() != grid.len() {
            return bad("a grid has the wrong size");
        }
        for p in &file.places {
            let inside =
                Position::from_degrees(p.at[0], p.at[1]).and_then(|p| grid.cell(grid.metres(p)));
            if inside.is_none() {
                return bad("a place lies outside the map");
            }
            if !(50.0..=5000.0).contains(&p.radius_m) {
                return bad("a place's radius must be 50 to 5000 m");
            }
        }
        for at in file.wind.iter().filter_map(|w| w.at) {
            if Position::from_degrees(at[0], at[1]).is_none() {
                return bad("a weather station is not at a place");
            }
        }
        let river = file
            .river
            .map(|f| make_river(f, &grid, &height))
            .transpose()?;
        Ok(Self {
            name: file.name,
            grid,
            height,
            fuel,
            places: file.places,
            wind: file.wind,
            hills: file.hills,
            river,
        })
    }

    pub fn place_m(&self, p: &Place) -> [f64; 2] {
        Position::from_degrees(p.at[0], p.at[1]).map_or([0.0; 2], |q| self.grid.metres(q))
    }

    /// The reach a place floods from and the water depth there that reaches its
    /// lower quarter.
    pub fn flood_level(&self, p: &Place) -> Option<(usize, f64)> {
        let river = self.river.as_ref()?;
        let at = self.place_m(p);
        let (reach, _) = river.near[self.grid.cell(at)?];
        let mut heights: Vec<f32> = self
            .grid
            .around(at, p.radius_m)
            .into_iter()
            // The channel itself is not part of the village.
            .filter(|c| self.fuel[*c] == Fuel::None && river.near[*c].1 > 0.5)
            .map(|c| river.near[c].1)
            .collect();
        heights.sort_by(f32::total_cmp);
        let low = heights.get(heights.len() / 4)?;
        Some((usize::from(reach), f64::from(*low)))
    }

    /// Ground under water, given the depth in each reach. Water spreads only to
    /// ground it is connected to.
    pub fn flooded(&self, depth: &[f64]) -> Vec<bool> {
        let mut wet = vec![false; self.grid.len()];
        let Some(river) = &self.river else { return wet };
        let under = |c: usize| {
            let (r, above) = river.near[c];
            // The sea takes the water in without rising.
            self.height[c] > 0.0 && f64::from(above) < depth[usize::from(r)]
        };
        let mut next: VecDeque<usize> = river
            .reaches
            .iter()
            .filter_map(|r| self.grid.cell(r.at))
            .collect();
        while let Some(c) = next.pop_front() {
            if wet[c] || !under(c) {
                continue;
            }
            wet[c] = true;
            for (dx, dy) in [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                next.extend(self.grid.step_from(c, dx, dy).filter(|n| !wet[*n]));
            }
        }
        wet
    }
}

fn make_river(file: RiverFile, grid: &Grid, height: &[f32]) -> Result<River, RegionError> {
    let bad = |why| Err(RegionError::Content(why));
    if file.path.len() < 2 || file.inflows.is_empty() {
        return bad("the river needs a path and an inflow");
    }
    let ok = |p: &RiverPoint| p.width > 0.0 && p.bank > 0.0 && p.plain >= 0.0;
    if !file.path.iter().all(ok) || file.roughness.iter().any(|n| !(0.005..1.0).contains(n)) {
        return bad("a river width, bank or roughness is not usable");
    }
    if file.path.windows(2).any(|w| w[1].bed > w[0].bed) {
        return bad("the river must run downhill, from the top down");
    }
    let at: Option<Vec<[f64; 2]>> = file
        .path
        .iter()
        .map(|p| Position::from_degrees(p.at[0], p.at[1]).map(|q| grid.metres(q)))
        .collect();
    let Some(at) = at else {
        return bad("a river point is not a place");
    };
    let mut along = vec![0.0];
    for w in at.windows(2) {
        along.push(along[along.len() - 1] + distance(w[0], w[1]));
    }
    let length = along[along.len() - 1];
    let n = (length / River::REACH_M).round().clamp(4.0, 2000.0) as usize;
    let reach_m = length / n as f64;
    // Values along the path, straight lines between the given points.
    let along_path = |d: f64, f: &dyn Fn(usize) -> f64| {
        let i = along.partition_point(|a| *a <= d).clamp(1, along.len() - 1);
        let share = ((d - along[i - 1]) / (along[i] - along[i - 1]).max(1e-9)).clamp(0.0, 1.0);
        f(i - 1) + (f(i) - f(i - 1)) * share
    };
    let bed = |d: f64| along_path(d, &|i| file.path[i].bed);
    let reaches: Vec<Reach> = (0..n)
        .map(|i| {
            let d = (i as f64 + 0.5) * reach_m;
            let (up, down) = ((d - 500.0).max(0.0), (d + 500.0).min(length));
            Reach {
                at: [along_path(d, &|i| at[i][0]), along_path(d, &|i| at[i][1])],
                bed: bed(d),
                slope: ((bed(up) - bed(down)) / (down - up)).max(0.0005),
                width: along_path(d, &|i| file.path[i].width),
                bank: along_path(d, &|i| file.path[i].bank),
                plain: along_path(d, &|i| file.path[i].plain),
            }
        })
        .collect();
    let near = (0..grid.len())
        .map(|c| {
            let m = grid.middle(c);
            // Nearest point of the river, as a distance along it.
            let (mut best, mut where_) = (f64::INFINITY, 0.0);
            for i in 1..at.len() {
                let (a, b) = (at[i - 1], at[i]);
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let share = (((m[0] - a[0]) * dx + (m[1] - a[1]) * dy) / (dx * dx + dy * dy))
                    .clamp(0.0, 1.0);
                let away = distance(m, [a[0] + dx * share, a[1] + dy * share]);
                if away < best {
                    (best, where_) = (away, along[i - 1] + share * (along[i] - along[i - 1]));
                }
            }
            let reach = ((where_ / reach_m) as usize).min(n - 1);
            let channel = best <= grid.cell_m()[0] * 0.5;
            let above = if channel {
                0.0
            } else {
                (f64::from(height[c]) - bed(where_)).max(0.0) as f32
            };
            (reach as u16, above)
        })
        .collect();
    Ok(River {
        file,
        reaches,
        reach_m,
        near,
    })
}
