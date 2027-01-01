//! Web servers of the unit and of the 112 centre.

use super::{args::Args, Res};
use axum_server::tls_rustls::{RustlsAcceptor, RustlsConfig};
use hyper_util::{
    rt::{TokioExecutor, TokioTimer},
    server::conn::auto::Builder,
};
use phryktoria::{
    guard::{Guard, HEADER_TIME},
    watch::{self, Watch},
};
use std::{
    error::Error,
    io,
    net::{SocketAddr, TcpListener},
    sync::Arc,
    time::Duration,
};

/// Silence after which systemd restarts the unit is three times this long.
const SIGN_OF_LIFE: Duration = Duration::from_secs(10);

pub struct Site {
    pub name: &'static str,
    pub addr: String,
    pub tls: bool,
    /// Meant for everyone, so it may run without a certificate.
    pub open: bool,
    /// Connections at a time, in total and for each address.
    pub limit: (usize, usize),
    pub routes: axum::Router,
}

async fn stopped() -> io::Result<()> {
    use tokio::signal::unix::{signal, SignalKind};
    let mut end = signal(SignalKind::terminate())?;
    tokio::select! {
        r = tokio::signal::ctrl_c() => r,
        _ = end.recv() => Ok(()),
    }
}

/// Serve until the program is told to stop. While every job runs, systemd hears
/// so every few seconds.
// `ring` builds on every field computer with a C compiler alone. The library
// marks it deprecated only because it lacks post-quantum key exchange.
#[allow(deprecated)]
pub fn run(args: &Args, sites: Vec<Site>, watch: &Watch) -> Res<()> {
    rustls::crypto::ring::default_provider()
        .install_default()
        .map_err(|_| "TLS is already set up")?;
    tokio::runtime::Runtime::new()?.block_on(async {
        let mut tasks = tokio::task::JoinSet::new();
        for s in sites {
            let l = TcpListener::bind(&s.addr).map_err(|e| format!("{}: {e}", s.addr))?;
            l.set_nonblocking(true)?;
            let here = l.local_addr()?;
            if !s.tls && !s.open && !here.ip().is_loopback() {
                return Err(format!("{} on {here} needs --tls-cert and --tls-key", s.name).into());
            }
            println!(
                "{:<9} {}://{here}",
                s.name,
                if s.tls { "https" } else { "http" }
            );
            let guard = Guard::new(s.limit.0, s.limit.1);
            let service = s.routes.into_make_service_with_connect_info::<SocketAddr>();
            let server = axum_server::from_tcp(l)?.http1_only();
            if s.tls {
                let config = tls(args.need("--tls-cert")?, args.need("--tls-key")?).await?;
                let accept = RustlsAcceptor::new(config).handshake_timeout(HEADER_TIME);
                let mut server = server.acceptor(accept.acceptor(guard));
                impatient(server.http_builder());
                tasks.spawn(server.serve(service));
            } else {
                let mut server = server.acceptor(guard);
                impatient(server.http_builder());
                tasks.spawn(server.serve(service));
            }
        }
        watch::notify("READY=1")?;
        let mut alive = tokio::time::interval(SIGN_OF_LIFE);
        loop {
            tokio::select! {
                Some(r) = tasks.join_next() => { r??; }
                r = stopped() => { r?; break; }
                _ = alive.tick() => {
                    let hanging = watch.hanging();
                    if hanging.is_empty() {
                        // Systemd may itself be restarting; the next one counts.
                        let _ = watch::notify("WATCHDOG=1");
                    } else {
                        eprintln!("no progress: {}", hanging.join(", "));
                    }
                }
            }
        }
        Ok::<_, Box<dyn Error>>(())
    })
}

/// HTTP/1 only: a server that waits to learn the version waits without a limit.
fn impatient(b: &mut Builder<TokioExecutor>) {
    b.http1()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_TIME);
}

async fn tls(cert: &str, key: &str) -> io::Result<RustlsConfig> {
    let config = RustlsConfig::from_pem_file(cert, key).await?;
    let mut inner = (*config.get_inner()).clone();
    inner.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(RustlsConfig::from_config(Arc::new(inner)))
}
