//! Looks through the cameras, each at its own pace.

use super::{args::Args, warn, Res};
use phryktoria::{
    api::lock,
    camera::{
        self,
        grab::{grab, GrabError, Picture, Wanted},
        heat, place,
        smoke::{SmokeModel, SIDE},
        water, Camera, Persistence, Spot, Status, Task,
    },
    node::Node,
    now,
    region::Region,
    sensors::{Reading, View},
    watch::Watch,
    wire::Position,
};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Cameras take turns at the network, and a small computer needs a while for each.
const LONGEST: Duration = Duration::from_secs(900);

struct Eye {
    cam: Camera,
    at: Position,
    node: Arc<Mutex<Node>>,
    region: Option<Arc<Region>>,
    model: Option<Arc<Mutex<SmokeModel>>>,
    lasting: Persistence,
}

pub fn start(args: &Args, watch: &Watch, node: &Arc<Mutex<Node>>) -> Res<()> {
    let Some(file) = args.get("--cameras") else {
        return Ok(());
    };
    let list = camera::load(&fs::read_to_string(file)?)?;
    let smoke = |c: &Camera| matches!(c.look_for, Task::Smoke { .. });
    let model = match args.get("--smoke-model") {
        Some(m) => Some(Arc::new(Mutex::new(SmokeModel::open(Path::new(m))?))),
        None if list.iter().any(smoke) => {
            return Err("a camera that looks for smoke needs --smoke-model FILE".into());
        }
        None => None,
    };
    println!("Cameras   {}", list.len());
    let region = {
        let mut n = lock(node);
        n.sensors.cameras = list.iter().map(Status::new).collect();
        n.forecaster.as_ref().map(|f| f.region().clone())
    };
    for (i, cam) in list.into_iter().enumerate() {
        let at = Position::from_degrees(cam.at[0], cam.at[1]).ok_or("not a place")?;
        let mut eye = Eye {
            at,
            node: node.clone(),
            region: region.clone(),
            model: model.clone(),
            lasting: Persistence::default(),
            cam,
        };
        let pause = Duration::from_secs(eye.cam.every_s.into());
        let mut due = Instant::now();
        let name = format!("camera {}", eye.cam.id);
        watch.within(LONGEST, &name, Duration::from_millis(500), move || {
            if Instant::now() < due {
                return;
            }
            due = Instant::now() + pause;
            let done = eye.look();
            let mut n = lock(&eye.node);
            let Some(s) = n.sensors.cameras.get_mut(i) else {
                return;
            };
            match done {
                Ok(()) => (s.heard, s.fault) = (Some(now()), None),
                Err(e) => {
                    let text = e.to_string();
                    if s.fault.as_ref() != Some(&text) {
                        eprintln!("camera {}: {text}", s.name);
                    }
                    s.fault = Some(text);
                }
            }
        })?;
    }
    Ok(())
}

fn one(source: &str, wanted: Wanted) -> Result<Picture, GrabError> {
    let first = grab(source, wanted)?.into_iter().next();
    first.ok_or_else(|| GrabError::None("empty".into()))
}

impl Eye {
    fn look(&mut self) -> Res<()> {
        match &self.cam.look_for {
            Task::Water(g) => self.measure(&g.clone()),
            Task::Heat(set) => {
                let pic = one(&self.cam.source, Wanted::Thermal)?;
                let plane = pic.plane().ok_or("not a thermal picture")?;
                let spots = heat::find(&set.degrees(plane), set);
                self.report(&pic, &spots)
            }
            Task::Smoke { min_score } => {
                let pic = one(&self.cam.source, Wanted::Colour(SIDE))?;
                let model = self.model.as_ref().ok_or("no smoke model")?;
                // One at a time: the network uses every core as it is.
                let spots = lock(model).find(&pic.bytes, pic.width, pic.height, *min_score)?;
                self.report(&pic, &spots)
            }
        }
    }

    fn report(&mut self, pic: &Picture, spots: &[Spot]) -> Res<()> {
        let shape = pic.width as f64 / pic.height as f64;
        for s in self.lasting.next(spots, &self.cam.ignore) {
            let ray = self.cam.aim.foot(&s.area, shape);
            let map = self.region.as_ref();
            let v = View {
                camera: self.cam.id.clone(),
                name: self.cam.name.clone(),
                from: self.at,
                bearing: ray.bearing,
                fix: map.and_then(|r| place::on_ground(r, self.at, self.cam.aim.mast_m, ray)),
            };
            // A statement of its own, so the node is free while the picture is made.
            let seen = warn("camera", lock(&self.node).see(v, now()));
            if let Some(Some(d)) = seen {
                if let Some(p) = warn("picture", pic.jpeg(&s.area)) {
                    lock(&self.node).keep_picture(d.id, p);
                }
            }
        }
        Ok(())
    }

    fn measure(&self, g: &water::Gauge) -> Res<()> {
        let film: Option<Vec<_>> = grab(&self.cam.source, Wanted::Film)?
            .iter()
            .map(Picture::plane)
            .collect();
        let level = water::level(&film.ok_or("not a grey film")?, g)
            .ok_or("the water's edge is not clear")?;
        let r = Reading {
            id: g.sensor.to_ascii_lowercase(),
            values: serde_json::json!({ &g.field: level }),
            battery: None,
            at: None,
        };
        warn("camera", lock(&self.node).feed_sensor(&r, now()));
        Ok(())
    }
}
