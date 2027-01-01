//! Work that repeats in the background, and proof that it still does.
//!
//! A job that panics is started again. If a job hangs, the unit stops telling
//! systemd that it is well, and systemd restarts the program.

use std::{
    io,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// No round of an ordinary job takes this long, unless it hangs.
const TOO_LONG: Duration = Duration::from_secs(180);
const AFTER_PANIC: Duration = Duration::from_secs(1);

#[derive(Debug)]
struct Job {
    name: String,
    /// When the round that runs now began. None between two rounds.
    busy: Option<Instant>,
    limit: Duration,
}

/// The jobs of this program.
#[derive(Debug, Clone, Default)]
pub struct Watch(Arc<Mutex<Vec<Job>>>);

impl Watch {
    fn with<T>(&self, f: impl FnOnce(&mut Vec<Job>) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
    /// Run `f` again and again in a thread of its own, with a pause in between.
    pub fn every(
        &self,
        name: &str,
        pause: Duration,
        f: impl FnMut() + Send + 'static,
    ) -> io::Result<()> {
        self.within(TOO_LONG, name, pause, f)
    }
    /// The same for a job whose rounds may take up to `limit`.
    pub fn within(
        &self,
        limit: Duration,
        name: &str,
        pause: Duration,
        mut f: impl FnMut() + Send + 'static,
    ) -> io::Result<()> {
        let (watch, label) = (self.clone(), name.to_owned());
        let me = self.with(|jobs| {
            jobs.push(Job {
                name: label.clone(),
                busy: None,
                limit,
            });
            jobs.len() - 1
        });
        let mark = move |at: Option<Instant>| {
            watch.with(|jobs| {
                if let Some(j) = jobs.get_mut(me) {
                    j.busy = at;
                }
            });
        };
        std::thread::Builder::new()
            .name(label.clone())
            .spawn(move || loop {
                mark(Some(Instant::now()));
                // State stays valid: every change is one database transaction.
                let done = catch_unwind(AssertUnwindSafe(&mut f));
                mark(None);
                if done.is_err() {
                    eprintln!("{label}: stopped unexpectedly and starts again");
                    std::thread::sleep(AFTER_PANIC.max(pause));
                } else {
                    std::thread::sleep(pause);
                }
            })?;
        Ok(())
    }
    /// Names of jobs that hang.
    pub fn hanging(&self) -> Vec<String> {
        self.with(|jobs| {
            jobs.iter()
                .filter(|j| j.busy.is_some_and(|b| b.elapsed() > j.limit))
                .map(|j| j.name.clone())
                .collect()
        })
    }
}

/// Tell systemd something, if it started this program.
pub fn notify(state: &str) -> io::Result<()> {
    std::env::var_os("NOTIFY_SOCKET").map_or(Ok(()), |to| send(&to, state))
}

#[cfg(target_os = "linux")]
fn send(to: &std::ffi::OsStr, state: &str) -> io::Result<()> {
    use std::os::{
        linux::net::SocketAddrExt,
        unix::{
            ffi::OsStrExt,
            net::{SocketAddr, UnixDatagram},
        },
    };
    let to = match to.as_bytes().strip_prefix(b"@") {
        Some(name) => SocketAddr::from_abstract_name(name)?,
        None => SocketAddr::from_pathname(to)?,
    };
    UnixDatagram::unbound()?.send_to_addr(state.as_bytes(), &to)?;
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn send(_: &std::ffi::OsStr, _: &str) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn wait(mut ok: impl FnMut() -> bool) -> bool {
        (0..500).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            ok()
        })
    }

    #[test]
    fn a_job_that_panics_goes_on() {
        let (w, n) = (Watch::default(), Arc::new(AtomicU32::new(0)));
        let count = n.clone();
        w.every("shaky", Duration::from_millis(1), move || {
            let now = count.fetch_add(1, Ordering::SeqCst);
            assert_ne!(now, 1, "the second round fails");
        })
        .unwrap();
        assert!(wait(|| n.load(Ordering::SeqCst) > 5));
    }

    #[test]
    fn a_job_that_hangs_is_noticed() {
        let w = Watch::default();
        w.every("quick", Duration::from_millis(1), || ()).unwrap();
        w.within(Duration::from_millis(200), "stuck", Duration::ZERO, || {
            std::thread::sleep(Duration::from_secs(3600));
        })
        .unwrap();
        assert!(w.hanging().is_empty());
        assert!(wait(|| w.hanging() == ["stuck"]));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn systemd_hears_from_the_unit() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("notify");
        let s = std::os::unix::net::UnixDatagram::bind(&path).unwrap();
        send(path.as_os_str(), "READY=1").unwrap();
        let mut b = [0; 32];
        let n = s.recv(&mut b).unwrap();
        assert_eq!(&b[..n], b"READY=1");
    }
}
