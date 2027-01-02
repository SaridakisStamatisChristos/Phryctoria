//! Fetches pictures through ffmpeg, which opens nearly every camera there is.

use super::{Area, Plane};
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Debug, thiserror::Error)]
pub enum GrabError {
    #[error("ffmpeg cannot be started: {0}")]
    Start(std::io::Error),
    #[error("no picture within {} s", PATIENCE.as_secs())]
    Slow,
    #[error("no picture: {0}")]
    None(String),
}

/// A camera that answers at all does so within this time.
const PATIENCE: Duration = Duration::from_secs(40);
/// No set of pictures asked for here comes near this size.
const LARGEST: u64 = 64 << 20;

/// A picture as ffmpeg gives it: one or three values for each pixel.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Most a value can be: 255, or 65,535 with two bytes for each.
    pub most: u32,
    pub bytes: Vec<u8>,
}

/// What to ask of the camera.
#[derive(Debug, Clone, Copy)]
pub enum Wanted {
    /// One colour picture that fits a square of this side.
    Colour(usize),
    /// One picture with every step of temperature kept.
    Thermal,
    /// Three seconds of film in grey.
    Film,
}

fn run(mut c: Command, input: Option<Vec<u8>>) -> Result<Vec<u8>, GrabError> {
    c.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = c
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(GrabError::Start)?;
    if let (Some(mut to), Some(data)) = (child.stdin.take(), input) {
        std::thread::spawn(move || to.write_all(&data));
    }
    let collect = |from: Option<Box<dyn Read + Send>>, most: u64| {
        std::thread::spawn(move || {
            let mut all = Vec::new();
            if let Some(f) = from {
                // What arrived before an error still counts.
                let _ = f.take(most).read_to_end(&mut all);
            }
            all
        })
    };
    let out = collect(child.stdout.take().map(|o| Box::new(o) as _), LARGEST);
    let err = collect(child.stderr.take().map(|o| Box::new(o) as _), 64 << 10);
    let begun = Instant::now();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(_)) => break true,
            Ok(None) if begun.elapsed() < PATIENCE => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => break false,
        }
    };
    if !ended {
        let _ = child.kill();
        let _ = child.wait();
    }
    let (out, err) = (
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default(),
    );
    if !ended {
        return Err(GrabError::Slow);
    }
    if out.is_empty() {
        let text = String::from_utf8_lossy(&err);
        // The first line names the cause. Before it stands which part of ffmpeg spoke.
        let first = text.lines().next().unwrap_or("no reason given");
        let first = first.rsplit_once("] ").map_or(first, |(_, t)| t);
        return Err(GrabError::None(first.chars().take(200).collect()));
    }
    Ok(out)
}

/// Address without user name and password, for messages.
fn without_secrets(text: &str, source: &str) -> String {
    let hidden = source.split_once("://").and_then(|(kind, rest)| {
        let (_, host) = rest.split_once('@')?;
        Some(format!("{kind}://{host}"))
    });
    hidden.map_or_else(|| text.to_owned(), |h| text.replace(source, &h))
}

/// The address of a single picture on a web server.
fn is_still(source: &str) -> bool {
    let path = source.split(['?', '#']).next().unwrap_or_default();
    let kind = path.rsplit_once('.').map_or("", |(_, k)| k);
    let known = ["jpg", "jpeg", "png"];
    source.starts_with("http") && known.iter().any(|k| kind.eq_ignore_ascii_case(k))
}

/// Pictures from a camera.
pub fn grab(source: &str, wanted: Wanted) -> Result<Vec<Picture>, GrabError> {
    let mut c = Command::new("ffmpeg");
    c.args(["-nostdin", "-hide_banner", "-loglevel", "error"]);
    // Nothing but cameras and files: no lists that lead elsewhere.
    c.args([
        "-protocol_whitelist",
        "file,http,https,tcp,udp,rtp,rtsp,tls,crypto",
    ]);
    if source.starts_with("rtsp") {
        // Over TCP, as lost packets leave grey blocks that look like smoke.
        c.args(["-rtsp_transport", "tcp"]);
    }
    if source.starts_with("/dev/video") {
        c.args(["-f", "v4l2"]);
    }
    if is_still(source) {
        // Otherwise ffmpeg gives up when a camera does not say how long it is.
        c.args(["-f", "image2pipe"]);
    }
    c.args(["-i", source, "-an"]);
    match wanted {
        Wanted::Colour(n) => c.args([
            "-vf",
            &format!("scale={n}:{n}:force_original_aspect_ratio=decrease:flags=bilinear+accurate_rnd+full_chroma_int+full_chroma_inp"),
            "-frames:v",
            "1",
            "-pix_fmt",
            "rgb24",
            "-c:v",
            "ppm",
        ]),
        Wanted::Thermal => c.args(["-frames:v", "1", "-pix_fmt", "gray16be", "-c:v", "pgm"]),
        Wanted::Film => c.args([
            "-vf",
            "fps=4,scale=960:960:force_original_aspect_ratio=decrease",
            "-frames:v",
            "12",
            "-pix_fmt",
            "gray",
            "-c:v",
            "pgm",
        ]),
    };
    c.args(["-f", "image2pipe", "-"]);
    let raw = run(c, None).map_err(|e| match e {
        GrabError::None(t) => GrabError::None(without_secrets(&t, source)),
        e => e,
    })?;
    parse(&raw).ok_or_else(|| GrabError::None("the picture is damaged".into()))
}

/// Cuts a stream of PGM and PPM pictures apart.
pub fn parse(mut b: &[u8]) -> Option<Vec<Picture>> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let depth = match b.get(..2)? {
            b"P5" => 1,
            b"P6" => 3,
            _ => return None,
        };
        b = &b[2..];
        let mut number = || {
            let skip = b.iter().position(|c| !c.is_ascii_whitespace())?;
            b = &b[skip..];
            let len = b.iter().position(|c| !c.is_ascii_digit())?;
            let n: usize = std::str::from_utf8(&b[..len]).ok()?.parse().ok()?;
            b = &b[len..];
            (1..=65_535).contains(&n).then_some(n)
        };
        let (width, height, most) = (number()?, number()?, number()?);
        let each = if most > 255 { 2 } else { 1 };
        let size = width * height * depth * each;
        let bytes = b.get(1..=size)?.to_vec();
        b = &b[1 + size..];
        out.push(Picture {
            width,
            height,
            most: most as u32,
            bytes,
        });
    }
    (!out.is_empty()).then_some(out)
}

impl Picture {
    /// Values from 0 to 1, for a picture in grey.
    pub fn plane(&self) -> Option<Plane> {
        let most = self.most as f32;
        let cells = if self.most > 255 {
            let (pairs, _) = self.bytes.as_chunks::<2>();
            pairs
                .iter()
                .map(|p| f32::from(u16::from_be_bytes(*p)) / most)
                .collect()
        } else {
            self.bytes.iter().map(|v| f32::from(*v) / most).collect()
        };
        Plane::new(self.width, self.height, cells)
    }

    /// A small JPEG with a frame around the spot, for the operator.
    pub fn jpeg(&self, mark: &Area) -> Result<Vec<u8>, GrabError> {
        let kind = if self.bytes.len() == self.width * self.height * 3 && self.most == 255 {
            "P6"
        } else {
            "P5"
        };
        let mut data = format!("{kind}\n{} {}\n{}\n", self.width, self.height, self.most);
        let mut all = std::mem::take(&mut data).into_bytes();
        all.extend(&self.bytes);
        let [x, y, r, b] = mark;
        let pad = 0.01;
        let filter = format!(
            "drawbox=x=iw*{:.4}:y=ih*{:.4}:w=iw*{:.4}:h=ih*{:.4}:color=red:t=2",
            (x - pad).max(0.0),
            (y - pad).max(0.0),
            r - x + 2.0 * pad,
            b - y + 2.0 * pad
        );
        // Spread the values, or a 16-bit thermal picture would look black.
        let filter = if kind == "P5" {
            format!("normalize,format=yuvj420p,{filter}")
        } else {
            format!("format=yuvj420p,{filter}")
        };
        let mut c = Command::new("ffmpeg");
        c.args(["-hide_banner", "-loglevel", "error", "-f", "image2pipe"]);
        c.args(["-c:v", if kind == "P5" { "pgm" } else { "ppm" }, "-i", "-"]);
        c.args(["-vf", &filter, "-frames:v", "1", "-q:v", "5"]);
        c.args(["-f", "mjpeg", "-"]);
        run(c, Some(all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_of_pictures_is_cut_apart() {
        let s = b"P5\n2 1\n255\n\x00\xffP6\n1 1\n255\nabcP5\n1 1\n65535\n\x80\x00";
        let p = parse(s).unwrap();
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].plane().unwrap().cells, [0.0, 1.0]);
        assert_eq!(p[1].bytes, b"abc");
        assert!((p[2].plane().unwrap().cells[0] - 0.5).abs() < 1e-4);
        assert_eq!(parse(&s[..s.len() - 1]), None, "cut short");
        for bad in [
            &b""[..],
            b"GIF",
            b"P5\n0 1\n255\n",
            b"P5\n9",
            b"P5\n9 9 255 ",
        ] {
            assert_eq!(parse(bad), None);
        }
    }
    /// Runs the real ffmpeg, if this machine has it.
    #[test]
    fn every_kind_of_picture_can_be_fetched() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("ffmpeg is not installed, so nothing was tested");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.ppm");
        let mut ppm = b"P6\n200 100\n255\n".to_vec();
        ppm.extend([200, 40, 10].repeat(20_000));
        std::fs::write(&p, ppm).unwrap();
        let p = p.to_string_lossy();
        let c = &grab(&p, Wanted::Colour(1024)).unwrap()[0];
        assert_eq!((c.width, c.height, c.most), (1024, 512, 255));
        let near = |a: u8, b: u8| a.abs_diff(b) < 4;
        assert!(near(c.bytes[0], 200) && near(c.bytes[1], 40) && near(c.bytes[2], 10));
        let t = &grab(&p, Wanted::Thermal).unwrap()[0];
        assert_eq!((t.width, t.most, t.bytes.len()), (200, 65_535, 40_000));
        for pic in [c, t] {
            let jpeg = pic.jpeg(&[0.2, 0.2, 0.4, 0.4]).unwrap();
            assert_eq!(jpeg[..2], [0xFF, 0xD8]);
        }
        let e = grab("/no/such/file", Wanted::Film).unwrap_err().to_string();
        assert!(e.contains("No such file"), "{e}");
    }
    #[test]
    fn single_pictures_are_told_from_streams() {
        for still in [
            "http://a/x.jpg",
            "https://a/b.JPEG?size=2",
            "http://a.b/x.png#1",
        ] {
            assert!(is_still(still), "{still}");
        }
        for other in [
            "rtsp://a/x.jpg",
            "http://a/live.mjpg",
            "http://a.jpg/live",
            "x.jpg",
        ] {
            assert!(!is_still(other), "{other}");
        }
    }
    #[test]
    fn passwords_stay_out_of_messages() {
        let s = "rtsp://user:secret@10.0.0.5/1";
        let m = without_secrets("rtsp://user:secret@10.0.0.5/1: refused", s);
        assert_eq!(m, "rtsp://10.0.0.5/1: refused");
        assert_eq!(without_secrets("x: refused", "x"), "x: refused");
    }
}
