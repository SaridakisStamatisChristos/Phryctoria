//! Keeps the open Wi-Fi from starving the rest of the unit.
//!
//! The public page, the console and the link to 112 run in one program and share
//! its sockets. Without limits, one phone that opens connections and says nothing
//! could stop all three.

use axum::{
    extract::Request,
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
use axum_server::accept::Accept;
use std::{
    collections::HashMap,
    future::{ready, Ready},
    io,
    net::IpAddr,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};

/// How long a phone may take to say what it wants.
pub const HEADER_TIME: Duration = Duration::from_secs(10);
/// How long one request may take altogether.
const REQUEST_TIME: Duration = Duration::from_secs(20);

#[derive(Debug, Default)]
struct Open {
    all: usize,
    by: HashMap<IpAddr, usize>,
}

/// Accepts connections up to a limit, in total and for each address.
#[derive(Debug, Clone)]
pub struct Guard {
    open: Arc<Mutex<Open>>,
    most: usize,
    each: usize,
}

impl Guard {
    pub fn new(most: usize, each: usize) -> Self {
        Self {
            open: Arc::default(),
            most,
            each,
        }
    }
    fn enter(&self, ip: IpAddr) -> Option<Place> {
        let mut open = crate::api::lock(&self.open);
        let here = open.by.get(&ip).copied().unwrap_or(0);
        if open.all >= self.most || here >= self.each {
            return None;
        }
        open.all += 1;
        open.by.insert(ip, here + 1);
        Some(Place {
            open: self.open.clone(),
            ip,
        })
    }
}

/// One connection's place, given back when the connection ends.
#[derive(Debug)]
struct Place {
    open: Arc<Mutex<Open>>,
    ip: IpAddr,
}
impl Drop for Place {
    fn drop(&mut self) {
        let mut open = crate::api::lock(&self.open);
        open.all = open.all.saturating_sub(1);
        match open.by.get_mut(&self.ip) {
            Some(n) if *n > 1 => *n -= 1,
            _ => {
                open.by.remove(&self.ip);
            }
        }
    }
}

pub struct Guarded {
    stream: TcpStream,
    _place: Place,
}

impl<S> Accept<TcpStream, S> for Guard {
    type Stream = Guarded;
    type Service = S;
    type Future = Ready<io::Result<(Guarded, S)>>;

    fn accept(&self, stream: TcpStream, service: S) -> Self::Future {
        let place = stream
            .peer_addr()
            .map(|a| self.enter(a.ip().to_canonical()));
        ready(match place {
            Ok(Some(place)) => Ok((
                Guarded {
                    stream,
                    _place: place,
                },
                service,
            )),
            Ok(None) => Err(io::Error::other("too many connections")),
            Err(e) => Err(e),
        })
    }
}

impl AsyncRead for Guarded {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}
impl AsyncWrite for Guarded {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// Ends a request that trickles in or hangs.
pub async fn in_time(req: Request, next: Next) -> Response {
    tokio::time::timeout(REQUEST_TIME, next.run(req))
        .await
        .unwrap_or_else(|_| StatusCode::REQUEST_TIMEOUT.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_limited_and_come_back() {
        let g = Guard::new(3, 2);
        let (a, b): (IpAddr, IpAddr) = ([10, 0, 0, 1].into(), [10, 0, 0, 2].into());
        let first = g.enter(a).unwrap();
        let _second = g.enter(a).unwrap();
        assert!(g.enter(a).is_none(), "two for each address");
        let _third = g.enter(b).unwrap();
        assert!(g.enter(b).is_none(), "three in total");
        drop(first);
        assert!(g.enter(b).is_some());
        assert_eq!(g.open.lock().unwrap().by[&a], 1);
    }
}
