//! Runs the smoke camera over folders of pictures, each folder a series from one
//! camera in the order of its file names.
//!
//! `camera_check MODEL.onnx FOLDER...` prints for each folder the first picture
//! at which smoke would be reported. A file of the same name in `labels/` marks a
//! picture with smoke, as in the Pyronear data sets.

use phryktoria::camera::{
    grab::{grab, Wanted},
    smoke::{SmokeModel, SIDE},
    Persistence,
};
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let model = SmokeModel::open(Path::new(&args.next().ok_or("which model?")?))?;
    for folder in args {
        let mut files: Vec<_> = std::fs::read_dir(&folder)?
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "jpg"))
            .collect();
        files.sort();
        let smoke = |p: &Path| {
            let label = p.with_extension("txt");
            let name = label.file_name().unwrap_or_default();
            p.with_file_name("labels").join(name).exists()
        };
        let mut lasting = Persistence::default();
        let mut reported = Vec::new();
        for (i, f) in files.iter().enumerate() {
            let p = &grab(&f.to_string_lossy(), Wanted::Colour(SIDE))?[0];
            let spots = model.find(&p.bytes, p.width, p.height, 0.3)?;
            if let Some(s) = lasting.next(&spots, &[]).first() {
                if reported.is_empty() {
                    if let Ok(dir) = std::env::var("PICTURES") {
                        std::fs::write(Path::new(&dir).join(format!("{i}.jpg")), p.jpeg(&s.area)?)?;
                    }
                }
                reported.push(i);
            }
        }
        let begins = files.iter().position(|f| smoke(f));
        println!(
            "{folder}: {} pictures, smoke from {begins:?}, reported at {:?}, {} times",
            files.len(),
            reported.first(),
            reported.len()
        );
    }
    Ok(())
}
