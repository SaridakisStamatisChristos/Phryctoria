//! A serial port, such as a USB radio or a battery monitor.

use super::Res;
use rustix::{
    event::{poll, PollFd, PollFlags, Timespec},
    termios::{tcgetattr, tcsetattr, ControlModes, OptionalActions, SpecialCodeIndex},
};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    time::{Duration, Instant},
};

pub struct Serial(File);

impl Serial {
    /// Eight data bits, no parity, one stop bit, no flow control.
    pub fn open(path: &str, baud: u32) -> Res<Self> {
        let flags = (rustix::fs::OFlags::NOCTTY | rustix::fs::OFlags::NONBLOCK).bits();
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(flags.cast_signed())
            .open(path)
            .map_err(|e| format!("{path}: {e}"))?;
        let mut t = tcgetattr(&f).map_err(|e| format!("{path} is no serial port: {e}"))?;
        t.make_raw();
        t.control_modes |= ControlModes::CLOCAL | ControlModes::CREAD;
        t.control_modes -= ControlModes::CRTSCTS | ControlModes::CSTOPB;
        t.set_speed(baud)?;
        t.special_codes[SpecialCodeIndex::VMIN] = 0;
        t.special_codes[SpecialCodeIndex::VTIME] = 0;
        tcsetattr(&f, OptionalActions::Now, &t)?;
        Ok(Self(f))
    }

    /// What arrives within this time. Empty if nothing does.
    pub fn read(&mut self, wait: Duration) -> Res<Vec<u8>> {
        if !self.ready(PollFlags::IN, wait)? {
            return Ok(Vec::new());
        }
        let mut buf = [0u8; 1024];
        match self.0.read(&mut buf) {
            Ok(0) => Err("the device is gone".into()),
            Ok(n) => Ok(buf[..n].to_vec()),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn write(&mut self, mut b: &[u8]) -> Res<()> {
        let end = Instant::now() + Duration::from_secs(5);
        while !b.is_empty() {
            if Instant::now() > end || !self.ready(PollFlags::OUT, Duration::from_secs(5))? {
                return Err("the device takes nothing".into());
            }
            match self.0.write(b) {
                Ok(n) => b = &b[n..],
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    fn ready(&self, what: PollFlags, wait: Duration) -> Res<bool> {
        let mut fds = [PollFd::new(&self.0, what)];
        poll(&mut fds, Some(&Timespec::try_from(wait)?))?;
        let got = fds[0].revents();
        if got.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL) {
            return Err("the device is gone".into());
        }
        Ok(got.contains(what))
    }
}
