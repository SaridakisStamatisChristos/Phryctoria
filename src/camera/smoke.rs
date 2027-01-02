//! Smoke in an ordinary picture, found by a trained network.
//!
//! The network is a file the operator adds: an ONNX export of a YOLO detector
//! that knows one class, smoke. Its licence is its own, so it is not part of this
//! program.

use super::Spot;
use rten::{Model, Value, ValueOrView};
use rten_tensor::{prelude::*, NdTensor};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum SmokeError {
    #[error("the smoke model cannot be read: {0}")]
    Load(String),
    #[error("the smoke model does not fit: {0}")]
    Shape(&'static str),
    #[error("the smoke model failed: {0}")]
    Run(String),
}

pub struct SmokeModel(Model);

/// Side of the square picture the network takes.
pub const SIDE: usize = 1024;
/// Boxes that share this much of their area are one.
const SAME: f32 = 0.4;
const MOST: usize = 20;

impl SmokeModel {
    /// Loads the file and tries it on a grey picture, so that a wrong file stops
    /// the program at its start and not in a fire.
    pub fn open(path: &Path) -> Result<Self, SmokeError> {
        let m = Model::load_file(path).map_err(|e| SmokeError::Load(e.to_string()))?;
        let model = Self(m);
        model.find(&vec![128; 64 * 48 * 3], 64, 48, 0.5)?;
        Ok(model)
    }

    /// Smoke in an RGB picture of at most 1024 by 1024, surest first.
    pub fn find(
        &self,
        rgb: &[u8],
        width: usize,
        height: usize,
        min_score: f32,
    ) -> Result<Vec<Spot>, SmokeError> {
        let fits = (1..=SIDE).contains(&width) && (1..=SIDE).contains(&height);
        if !fits || rgb.len() != width * height * 3 {
            return Err(SmokeError::Shape("picture size"));
        }
        // In the middle of a grey square, as in the network's training.
        let (left, top) = ((SIDE - width) / 2, (SIDE - height) / 2);
        let mut data = vec![114.0 / 255.0; 3 * SIDE * SIDE];
        for (i, v) in rgb.iter().enumerate() {
            let (x, y) = (i / 3 % width + left, i / 3 / width + top);
            data[(i % 3) * SIDE * SIDE + y * SIDE + x] = f32::from(*v) / 255.0;
        }
        let x = NdTensor::from_data([1, 3, SIDE, SIDE], data);
        let (Some(&input), Some(&output)) =
            (self.0.input_ids().first(), self.0.output_ids().first())
        else {
            return Err(SmokeError::Shape("no input or output"));
        };
        let out = self
            .0
            .run(vec![(input, ValueOrView::from(x.view()))], &[output], None)
            .map_err(|e| SmokeError::Run(e.to_string()))?;
        let Some(Value::FloatTensor(out)) = out.into_iter().next() else {
            return Err(SmokeError::Shape("output"));
        };
        // One row each for middle, size and the score of the only class.
        let &[1, 5, n] = out.shape() else {
            return Err(SmokeError::Shape(
                "it must find one class, smoke, and give boxes with a score",
            ));
        };
        let v = out.to_vec();
        let (w, h) = (width as f32, height as f32);
        let mut spots: Vec<Spot> = (0..n)
            .filter(|i| v[4 * n + i] >= min_score)
            .map(|i| {
                let at = |k: usize| v[k * n + i];
                let x = [at(0) - at(2) / 2.0, at(0) + at(2) / 2.0];
                let y = [at(1) - at(3) / 2.0, at(1) + at(3) / 2.0];
                let x = x.map(|x| ((x - left as f32) / w).clamp(0.0, 1.0));
                let y = y.map(|y| ((y - top as f32) / h).clamp(0.0, 1.0));
                Spot {
                    area: [x[0], y[0], x[1], y[1]],
                    score: at(4),
                }
            })
            .filter(|s| s.area[0] < s.area[2] && s.area[1] < s.area[3])
            .collect();
        spots.sort_by(|a, b| b.score.total_cmp(&a.score));
        Ok(apart(spots))
    }
}

/// Keep the surest of each group of boxes that lie on one another.
fn apart(spots: Vec<Spot>) -> Vec<Spot> {
    let size = |a: &[f32; 4]| (a[2] - a[0]) * (a[3] - a[1]);
    let shared = |a: &[f32; 4], b: &[f32; 4]| {
        let w = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
        let h = (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
        w * h / (size(a) + size(b) - w * h)
    };
    let mut out: Vec<Spot> = Vec::new();
    for s in spots {
        if out.len() == MOST {
            break;
        }
        if out.iter().all(|o| shared(&o.area, &s.area) < SAME) {
            out.push(s);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_on_one_another_are_one() {
        let s = |x: f32, score| Spot {
            area: [x, 0.1, x + 0.1, 0.2],
            score,
        };
        let kept = apart(vec![s(0.1, 0.9), s(0.12, 0.8), s(0.5, 0.7)]);
        assert_eq!(kept, [s(0.1, 0.9), s(0.5, 0.7)]);
    }
    #[test]
    fn a_file_that_is_no_model_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.onnx");
        std::fs::write(&p, b"no model").unwrap();
        assert!(SmokeModel::open(&p).is_err());
    }
}
