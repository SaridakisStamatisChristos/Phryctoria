//! The way to 112, over one chosen network link.
//!
//! A field unit has several links at once: fibre, a 5G modem, a Starlink
//! terminal. Each gets its own [`CentreLink`], whose connections are tied to that
//! link's network device. The unit therefore knows which link really works, and
//! can move a report to the next one the moment the first fails.

use crate::wire::{hex, unhex};
use socket2::{Domain, Protocol, Socket, TcpKeepalive, Type};
use std::{
    fmt, io,
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::{Duration, Instant},
};
use ureq::{
    config::Config,
    http::Uri,
    tls::{Certificate, RootCerts, TlsConfig},
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{
            time, Buffers, ConnectionDetails, Connector, LazyBuffers, NextTimeout, RustlsConnector,
            Transport,
        },
    },
    Agent, Error, Timeout,
};

const CONNECT: Duration = Duration::from_secs(4);
const TOTAL: Duration = Duration::from_secs(12);

/// What went wrong matters: a broken link means "use another one", a refusal
/// means the link is fine and another would not help.
#[derive(Debug, thiserror::Error)]
pub enum UplinkError {
    #[error("link failed: {0}")]
    Link(String),
    #[error("112 refused the message (HTTP {0})")]
    Refused(u16),
}
impl From<Error> for UplinkError {
    fn from(e: Error) -> Self {
        match e {
            // A gateway answering in the centre's place is a link fault.
            Error::StatusCode(c @ 400..=499) => Self::Refused(c),
            e => Self::Link(e.to_string()),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("the 112 address must start with https://")]
    NotHttps,
    #[error("certificate of the 112 centre: {0}")]
    Certificate(String),
    #[error("network device {0}: {1}")]
    Device(String, io::Error),
}

/// How to reach the centre.
#[derive(Debug, Clone)]
pub struct Target<'a> {
    pub url: &'a str,
    /// The only certificate to accept, as PEM.
    pub cert: &'a [u8],
    /// Fixed address, so that no name server is needed. The certificate is still
    /// checked against the name in `url`.
    pub addr: Option<SocketAddr>,
}

pub struct CentreLink {
    agent: Agent,
    url: String,
}

impl CentreLink {
    /// `device` is a network device such as `wwan0`. Without one, the operating
    /// system chooses the route.
    pub fn new(t: &Target<'_>, device: Option<&str>) -> Result<Self, SetupError> {
        if !t.url.starts_with("https://") {
            return Err(SetupError::NotHttps);
        }
        if let Some(d) = device {
            // Find a missing permission or a misspelt name now, not in the field.
            socket(Domain::IPV4, Some(d))
                .map(drop)
                .or_else(|e| {
                    if e.kind() == io::ErrorKind::PermissionDenied {
                        Err(e)
                    } else {
                        check_name(d)
                    }
                })
                .map_err(|e| SetupError::Device(d.to_owned(), e))?;
        }
        let cert =
            Certificate::from_pem(t.cert).map_err(|e| SetupError::Certificate(e.to_string()))?;
        let config = Agent::config_builder()
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::new_with_certs(&[cert]))
                    .build(),
            )
            .proxy(None)
            .max_redirects(0)
            .timeout_connect(Some(CONNECT))
            .timeout_global(Some(TOTAL))
            // Satellite and mobile gateways forget idle connections silently.
            .max_idle_age(Duration::from_secs(20))
            .build();
        let via = Via {
            device: device.map(Into::into),
        };
        let agent = Agent::with_parts(
            config,
            via.chain(RustlsConnector::default()),
            Pinned(t.addr),
        );
        Ok(Self {
            agent,
            url: t.url.trim_end_matches('/').to_owned(),
        })
    }

    /// One round trip to the centre itself. A router or a sign-in page that
    /// answers in between cannot pass, because it lacks the certificate.
    pub fn ping(&self) -> Result<Duration, UplinkError> {
        let start = Instant::now();
        let r = self.agent.get(format!("{}/v1/ping", self.url)).call()?;
        if r.status() == 204 {
            Ok(start.elapsed())
        } else {
            Err(UplinkError::Link("unexpected reply".into()))
        }
    }

    /// Hand over a signed envelope. Returns the centre's receipt.
    pub fn deliver(&self, body: &[u8]) -> Result<Vec<u8>, UplinkError> {
        let mut r = self
            .agent
            .post(format!("{}/v1/reports", self.url))
            .content_type("application/octet-stream")
            .send(body)?;
        Ok(r.body_mut().with_config().limit(4096).read_to_vec()?)
    }

    /// Receipts and answers after a position, and the next position.
    pub fn news(&self, since: i64, hello: &[u8]) -> Result<(i64, Vec<Vec<u8>>), UplinkError> {
        let mut r = self
            .agent
            .get(format!("{}/v1/receipts?since={since}", self.url))
            .header("x-unit", hex(hello))
            .call()?;
        let text = r.body_mut().with_config().limit(1 << 20).read_to_string()?;
        let bad = || UplinkError::Link("unreadable reply".into());
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|_| bad())?;
        let list = v["receipts"].as_array().ok_or_else(bad)?;
        Ok((
            v["next"].as_i64().ok_or_else(bad)?,
            list.iter().filter_map(|x| unhex(x.as_str()?)).collect(),
        ))
    }
}

/// Strict reverse-path filtering makes Linux drop replies on every link except
/// the preferred one, so the reserve link looks dead.
pub fn drops_replies(device: &str) -> bool {
    let read = |d: &str| {
        let p = format!("/proc/sys/net/ipv4/conf/{d}/rp_filter");
        std::fs::read_to_string(p).ok()?.trim().parse::<u8>().ok()
    };
    // The kernel applies the higher of the two; 1 is strict and 2 is loose.
    read("all").max(read(device)) == Some(1)
}

/// A modem or a terminal may be plugged in later, so a missing device is
/// acceptable. A name that no device can have is not.
fn check_name(d: &str) -> io::Result<()> {
    let ok = (1..16).contains(&d.len()) && !d.contains(|c: char| c == '/' || c.is_whitespace());
    if ok {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a device name",
        ))
    }
}

fn socket(domain: Domain, device: Option<&str>) -> io::Result<Socket> {
    let s = Socket::new(domain, Type::STREAM, Some(Protocol::TCP))?;
    if let Some(d) = device {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        s.bind_device(Some(d.as_bytes()))?;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("cannot tie traffic to {d} on this system"),
        ));
    }
    Ok(s)
}

/// Uses the fixed address if there is one, otherwise asks a name server.
#[derive(Debug)]
struct Pinned(Option<SocketAddr>);
impl Resolver for Pinned {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let Some(a) = self.0 else {
            return DefaultResolver::default().resolve(uri, config, timeout);
        };
        let mut list = self.empty();
        list.push(a);
        Ok(list)
    }
}

/// Opens connections through one network device.
#[derive(Debug)]
struct Via {
    device: Option<Box<str>>,
}
impl Connector for Via {
    type Out = Tcp;
    fn connect(&self, d: &ConnectionDetails, _: Option<()>) -> Result<Option<Tcp>, Error> {
        let mut last = Error::HostNotFound;
        for addr in &d.addrs {
            let left = capped(&d.timeout, CONNECT)?;
            let open = || -> io::Result<TcpStream> {
                let s = socket(Domain::for_address(*addr), self.device.as_deref())?;
                s.connect_timeout(&(*addr).into(), left)?;
                s.set_tcp_nodelay(true)?;
                s.set_tcp_keepalive(&TcpKeepalive::new().with_time(Duration::from_secs(10)))?;
                Ok(s.into())
            };
            match open() {
                Ok(stream) => {
                    let buffers = LazyBuffers::new(
                        d.config.input_buffer_size(),
                        d.config.output_buffer_size(),
                    );
                    return Ok(Some(Tcp { stream, buffers }));
                }
                Err(e) => last = e.into(),
            }
        }
        Err(last)
    }
}

struct Tcp {
    stream: TcpStream,
    buffers: LazyBuffers,
}
impl fmt::Debug for Tcp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Tcp")
            .field(&self.stream.peer_addr().ok())
            .finish()
    }
}

fn timed(e: io::Error, reason: Timeout) -> Error {
    match e.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => Error::Timeout(reason),
        _ => e.into(),
    }
}
/// The time left, but never more than `max`.
fn capped(t: &NextTimeout, max: Duration) -> Result<Duration, Error> {
    let left = match t.after {
        time::Duration::Exact(d) => d.min(max),
        time::Duration::NotHappening => max,
    };
    if left.is_zero() {
        Err(Error::Timeout(t.reason))
    } else {
        Ok(left)
    }
}

impl Transport for Tcp {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }
    fn transmit_output(&mut self, amount: usize, t: NextTimeout) -> Result<(), Error> {
        self.stream.set_write_timeout(Some(capped(&t, TOTAL)?))?;
        self.stream
            .write_all(&self.buffers.output()[..amount])
            .map_err(|e| timed(e, t.reason))
    }
    fn await_input(&mut self, t: NextTimeout) -> Result<bool, Error> {
        self.stream.set_read_timeout(Some(capped(&t, TOTAL)?))?;
        let n = loop {
            match self.stream.read(self.buffers.input_append_buf()) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                r => break r.map_err(|e| timed(e, t.reason))?,
            }
        };
        self.buffers.input_appended(n);
        Ok(n > 0)
    }
    /// An idle connection is good if it is silent. Data or an end is not.
    fn is_open(&mut self) -> bool {
        let quiet = |s: &TcpStream| -> io::Result<bool> {
            s.set_nonblocking(true)?;
            let r = s.peek(&mut [0]);
            s.set_nonblocking(false)?;
            Ok(matches!(r, Err(e) if e.kind() == io::ErrorKind::WouldBlock))
        };
        quiet(&self.stream).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names_are_checked_and_late_devices_accepted() {
        assert!(check_name("wwan0").is_ok());
        for bad in ["", "a/b", "two words", "a-name-that-is-too-long"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn a_refusal_is_not_a_broken_link() {
        assert!(matches!(
            UplinkError::from(Error::StatusCode(422)),
            UplinkError::Refused(422)
        ));
        assert!(matches!(
            UplinkError::from(Error::StatusCode(502)),
            UplinkError::Link(_)
        ));
        assert!(matches!(
            UplinkError::from(Error::HostNotFound),
            UplinkError::Link(_)
        ));
    }
}
