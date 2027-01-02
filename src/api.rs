//! HTTP interface. The public page and the operator console are separate routers
//! meant for separate network interfaces: nothing on the public Wi-Fi can reach
//! an operator function.

use crate::{
    codes,
    error::ApiError,
    guard,
    keys::Revocation,
    links::Link,
    node::Node,
    now,
    power::Choice,
    sensors::{Reading, Sighting},
    sos::{Need, Report, ReportId, Source},
    store::Accepted,
    view,
    wire::{unhex, Position},
};
use axum::{
    extract::{ConnectInfo, DefaultBodyLimit, Path, Query, Request, State},
    http::{header, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Extension, Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    hash::{BuildHasher, RandomState},
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard},
};
use subtle::ConstantTimeEq;

#[derive(Clone)]
pub struct App {
    node: Arc<Mutex<Node>>,
    /// Random per start, so stored counts cannot be traced to an address.
    salt: RandomState,
    /// Where the page is served with a certificate phones trust, if anywhere.
    secure_url: Option<Arc<str>>,
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every change is one database transaction, so state stays valid even if a
    // handler panicked while holding the lock.
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Run a closure on shared state away from the async threads: it waits for disk.
pub async fn blocking<S: Send + 'static, T: Send + 'static>(
    state: Arc<Mutex<S>>,
    f: impl FnOnce(&mut S) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(move || f(&mut lock(&state)))
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))?
}

// ---- operators ----

/// The signed-in operator's name.
#[derive(Clone)]
pub struct Operator(pub String);

/// One line of `operators.json`. Only a hash of each token is stored.
#[derive(Clone, Serialize, Deserialize)]
pub struct OperatorEntry {
    pub name: String,
    pub token_sha256: String,
}
#[derive(Clone)]
pub struct Operators(Arc<Vec<(String, [u8; 32])>>);

impl Operators {
    pub fn new(entries: Vec<OperatorEntry>) -> Option<Self> {
        let list: Option<Vec<_>> = entries
            .into_iter()
            .map(|e| Some((e.name, unhex(&e.token_sha256)?.try_into().ok()?)))
            .collect();
        Some(Self(Arc::new(list?)))
    }
    fn find(&self, token: &str) -> Option<Operator> {
        let given: [u8; 32] = Sha256::digest(token).into();
        // Look at every entry, so timing says nothing about which one matched.
        self.0.iter().fold(None, |hit, (name, want)| {
            if bool::from(given.ct_eq(want)) {
                Some(Operator(name.clone()))
            } else {
                hit
            }
        })
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (code, msg) = match self {
            Self::Bad(m) => (StatusCode::UNPROCESSABLE_ENTITY, m),
            Self::Denied => (StatusCode::UNAUTHORIZED, "not signed in".into()),
            Self::NotFound => (StatusCode::NOT_FOUND, "not found".into()),
            Self::TooMany => (
                StatusCode::TOO_MANY_REQUESTS,
                "too many reports from this phone, go to the unit".into(),
            ),
            Self::Internal(m) => {
                eprintln!("error: {m}");
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "the unit could not save this, try again".into(),
                )
            }
        };
        (code, Json(json!({ "error": msg }))).into_response()
    }
}
type Api = Result<Json<Value>, ApiError>;

impl App {
    pub fn new(node: Arc<Mutex<Node>>, secure_url: Option<&str>) -> Self {
        Self {
            node,
            salt: RandomState::new(),
            secure_url: secure_url.map(Into::into),
        }
    }
    async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Node) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        blocking(self.node.clone(), f).await
    }
}

pub fn asset(
    kind: &'static str,
    body: &'static str,
) -> impl Clone + Fn() -> std::future::Ready<Response> {
    move || std::future::ready(([(header::CONTENT_TYPE, kind)], body).into_response())
}
pub const HTML: &str = "text/html; charset=utf-8";
pub const CSS: &str = "text/css; charset=utf-8";
pub const JS: &str = "text/javascript; charset=utf-8";

pub async fn protect(req: Request, next: Next) -> Response {
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    for (k, v) in [
        (
            "content-security-policy",
            "default-src 'self'; img-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("cache-control", "no-store"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    r
}

pub fn shared_assets<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(
            "/common.js",
            get(asset(JS, include_str!("../web/common.js"))),
        )
        .route(
            "/style.css",
            get(asset(CSS, include_str!("../web/style.css"))),
        )
}

/// Routes for the open Wi-Fi. `encrypted` says whether this copy runs over TLS.
pub fn public(app: App, encrypted: bool) -> Router {
    let home = match app.secure_url.clone().filter(|_| !encrypted) {
        // Phones share a position only with a page they trust, so go there.
        Some(url) => get(move || std::future::ready(Redirect::temporary(&url))),
        None => get(asset(HTML, include_str!("../web/sos.html"))),
    };
    Router::new()
        .route("/", home)
        .route("/sos.js", get(asset(JS, include_str!("../web/sos.js"))))
        .route("/api/status", get(status))
        .route("/api/sos", post(file_report))
        .route("/api/sos/{id}", get(report_state))
        .merge(shared_assets())
        // Phones probe odd addresses to detect a sign-in page. Send them home.
        .fallback(|| async { Redirect::temporary("/") })
        .layer(DefaultBodyLimit::max(4096))
        .layer(middleware::from_fn(guard::in_time))
        .layer(middleware::from_fn(protect))
        .with_state(app)
}

async fn status(State(app): State<App>) -> Api {
    app.with(|n| {
        let mode = n.mode();
        let alerts: Vec<Value> = n
            .live_alerts(now())?
            .into_iter()
            .map(|a| {
                let i = codes::lookup(a.code);
                json!({ "el": i.map(|i| i.el), "en": i.map(|i| i.en), "alert": a })
            })
            .collect();
        Ok(Json(
            json!({ "unit": n.cfg.name, "mode": mode, "alerts": alerts,
            "reaches_112": n.links.best_direct().is_some(), "now": now() }),
        ))
    })
    .await
}

async fn file_report(
    State(app): State<App>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    Json(mut r): Json<Report>,
) -> Result<Response, ApiError> {
    r.source = Source::WifiPage;
    not_a_sensor(&mut r);
    let sender = app.salt.hash_one(from.ip());
    let id = r.id;
    let (fresh, state) = app
        .with(move |n| match n.accept_report(r, sender, now())? {
            Accepted::Refused => Err(ApiError::TooMany),
            done => Ok((done == Accepted::New, describe(n, id)?)),
        })
        .await?;
    let code = if fresh {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((code, Json(state)).into_response())
}

/// Only the unit's own sensors may report as sensors.
fn not_a_sensor(r: &mut Report) {
    if r.need == Need::Hazard {
        r.need = Need::Other;
    }
}

fn describe(n: &Node, id: ReportId) -> Result<Value, ApiError> {
    let s = n.store().report(id)?.ok_or(ApiError::NotFound)?;
    Ok(json!({ "id": id, "state": s.state, "received": s.received,
        "delivered": s.delivered, "answered": s.answered, "note": s.note }))
}
async fn report_state(State(app): State<App>, Path(id): Path<String>) -> Api {
    let id = ReportId::parse(&id).ok_or(ApiError::NotFound)?;
    app.with(move |n| describe(n, id).map(Json)).await
}

/// Routes for the operator interface.
pub fn operator(app: App, operators: Operators) -> Router {
    let private = Router::new()
        .route("/api/snapshot", get(snapshot))
        .route("/api/audit", get(audit))
        .route("/api/orders", post(push_order))
        .route("/api/reports", post(log_call))
        .route("/api/readings", post(reading))
        .route("/api/fires", post(report_fire))
        .route("/api/fires/{id}/close", post(close_fire))
        .route("/api/fires/{id}/picture", get(picture))
        .route("/api/reports/{id}/answer", post(answer))
        .route("/api/links", post(set_link))
        .route("/api/cell5g", post(set_cell5g))
        .route("/api/health", post(set_health))
        .route("/api/power", post(set_power))
        .layer(middleware::from_fn_with_state(operators, require_operator));
    Router::new()
        .route("/", get(asset(HTML, include_str!("../web/console.html"))))
        .route(
            "/console.js",
            get(asset(JS, include_str!("../web/console.js"))),
        )
        .merge(shared_assets())
        .merge(private)
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(middleware::from_fn(protect))
        .with_state(app)
}

/// Where a LoRaWAN server on this machine delivers its readings. It has no
/// sign-in, so the program only ever opens it on the loopback address.
pub fn sensor_intake(app: App) -> Router {
    Router::new()
        .route("/", post(reading))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .with_state(app)
}

#[derive(Deserialize)]
struct Event {
    event: Option<String>,
}
#[derive(Deserialize)]
struct Sighted {
    lat: f64,
    lon: f64,
    #[serde(default)]
    minutes_ago: u32,
    #[serde(default = "nearly")]
    within_m: f64,
}
fn nearly() -> f64 {
    300.0
}
async fn report_fire(
    State(app): State<App>,
    Extension(who): Extension<Operator>,
    Json(s): Json<Sighted>,
) -> Api {
    let bad = |m: &str| ApiError::Bad(m.into());
    let at = Position::from_degrees(s.lat, s.lon).ok_or_else(|| bad("not a place"))?;
    if s.minutes_ago > 720 || !(20.0..=5000.0).contains(&s.within_m) {
        return Err(bad("a sighting may be 12 hours old and 5 km off at most"));
    }
    app.with(move |n| {
        let t = now();
        let sighting = Sighting {
            at,
            seen: t.saturating_sub(u64::from(s.minutes_ago) * 60),
            within_m: s.within_m,
        };
        let d = n.report_fire(sighting, t)?;
        n.store_mut()
            .record(&who.0, &format!("reported fire {}", d.id), t)?;
        Ok(Json(json!({ "detection": d })))
    })
    .await
}
async fn close_fire(
    State(app): State<App>,
    Extension(who): Extension<Operator>,
    Path(id): Path<u64>,
) -> Api {
    app.with(move |n| {
        if !n.sensors.close(id, now()) {
            return Err(ApiError::NotFound);
        }
        n.store_mut()
            .record(&who.0, &format!("closed fire {id}"), now())?;
        Ok(Json(json!({ "closed": true })))
    })
    .await
}

/// What a camera saw, so that a person can judge it.
async fn picture(State(app): State<App>, Path(id): Path<u64>) -> Result<Response, ApiError> {
    let jpeg = app
        .with(move |n| n.picture(id).map(<[u8]>::to_vec).ok_or(ApiError::NotFound))
        .await?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg")], jpeg).into_response())
}

async fn reading(State(app): State<App>, Query(q): Query<Event>, Json(body): Json<Value>) -> Api {
    let r = Reading::parse(q.event.as_deref(), &body).map_err(|e| ApiError::Bad(e.to_string()))?;
    let Some(r) = r else {
        return Ok(Json(json!({ "ignored": true })));
    };
    app.with(move |n| {
        let d = n.feed_sensor(&r, now())?;
        Ok(Json(json!({ "detection": d })))
    })
    .await
}

pub async fn require_operator(
    State(ops): State<Operators>,
    mut req: Request,
    next: Next,
) -> Response {
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok()?.strip_prefix("Bearer "));
    match token.and_then(|t| ops.find(t)) {
        Some(who) => {
            req.extensions_mut().insert(who);
            next.run(req).await
        }
        None => ApiError::Denied.into_response(),
    }
}

async fn snapshot(State(app): State<App>, Extension(who): Extension<Operator>) -> Api {
    app.with(move |n| Ok(Json(view::unit(n, &who.0, now())?)))
        .await
}

async fn audit(State(app): State<App>) -> Api {
    app.with(|n| {
        let list = n.store().audit(500)?;
        Ok(Json(
            list.into_iter()
                .map(|(at, who, action)| json!({ "at": at, "who": who, "action": action }))
                .collect(),
        ))
    })
    .await
}

#[derive(Deserialize)]
struct Order {
    hex: String,
}
/// A signed alert or a signed revocation, whichever the bytes hold.
async fn push_order(
    State(app): State<App>,
    Extension(who): Extension<Operator>,
    Json(b): Json<Order>,
) -> Api {
    let bytes = unhex(&b.hex).ok_or_else(|| ApiError::Bad("not a hex string".into()))?;
    app.with(move |n| {
        let t = now();
        let (kind, outcome) = if Revocation::is(&bytes) {
            ("revocation", n.accept_revocation(&bytes, t)?)
        } else {
            ("alert", n.accept_alert(&bytes, t)?)
        };
        n.store_mut()
            .record(&who.0, &format!("entered a signed {kind}"), t)?;
        Ok(Json(json!({ "kind": kind, "outcome": outcome })))
    })
    .await
}

/// An emergency call answered at the unit becomes a report like any other.
async fn log_call(
    State(app): State<App>,
    Extension(who): Extension<Operator>,
    Json(mut r): Json<Report>,
) -> Api {
    r.source = Source::VoiceCall;
    not_a_sensor(&mut r);
    app.with(move |n| {
        let (id, t) = (r.id, now());
        // Each call counts as its own sender: an operator is not a prankster.
        n.accept_report(
            r,
            u64::from_be_bytes(*id.0.first_chunk().unwrap_or(&[0; 8])),
            t,
        )?;
        n.store_mut()
            .record(&who.0, &format!("logged call {id}"), t)?;
        describe(n, id).map(Json)
    })
    .await
}

#[derive(Deserialize)]
pub struct Answer {
    #[serde(default)]
    note: String,
}
impl Answer {
    pub fn note(&self) -> String {
        self.note.trim().chars().take(160).collect()
    }
}
async fn answer(
    State(app): State<App>,
    Extension(who): Extension<Operator>,
    Path(id): Path<String>,
    Json(a): Json<Answer>,
) -> Api {
    let id = ReportId::parse(&id).ok_or(ApiError::NotFound)?;
    app.with(move |n| {
        let t = now();
        n.store_mut().answer(id, &who.0, &a.note(), t)?;
        n.store_mut().record(&who.0, &format!("answered {id}"), t)?;
        describe(n, id).map(Json)
    })
    .await
}

#[derive(Deserialize)]
struct LinkChange {
    link: Link,
    /// Null hands the link back to its automatic probe.
    up: Option<bool>,
}
async fn set_link(
    State(app): State<App>,
    Extension(who): Extension<Operator>,
    Json(c): Json<LinkChange>,
) -> Api {
    app.with(move |n| {
        n.links.force(c.link, c.up);
        n.tick(now())?;
        n.store_mut().record(
            &who.0,
            &format!("set link {:?} to {:?}", c.link, c.up),
            now(),
        )?;
        Ok(Json(json!({ "mode": n.mode() })))
    })
    .await
}

#[derive(Deserialize)]
struct Cell5gChange {
    on: bool,
}
async fn set_cell5g(
    State(app): State<App>,
    Extension(who): Extension<Operator>,
    Json(c): Json<Cell5gChange>,
) -> Api {
    app.with(move |n| {
        let cell = n.cell5g.as_mut().ok_or(ApiError::NotFound)?;
        cell.wanted = c.on;
        let what = if c.on { "on" } else { "off" };
        n.store_mut()
            .record(&who.0, &format!("switched responder 5G {what}"), now())?;
        Ok(Json(json!({ "cell5g": n.cell5g })))
    })
    .await
}

#[derive(Deserialize)]
struct PowerChange {
    /// The name of a part, or none for the generator.
    part: Option<String>,
    choice: Choice,
}
async fn set_power(
    State(app): State<App>,
    Extension(who): Extension<Operator>,
    Json(c): Json<PowerChange>,
) -> Api {
    app.with(move |n| {
        let p = n.power.as_mut().ok_or(ApiError::NotFound)?;
        if !p.choose(c.part.as_deref(), c.choice) {
            return Err(ApiError::NotFound);
        }
        let view = p.view(now());
        let name = c.part.as_deref().unwrap_or("the generator");
        let what = match c.choice {
            Choice::Auto => "automatic",
            Choice::On => "on",
            Choice::Off => "off",
        };
        n.store_mut()
            .record(&who.0, &format!("set {name} to {what}"), now())?;
        Ok(Json(json!({ "power": view })))
    })
    .await
}

#[derive(Deserialize)]
struct Health {
    battery: Option<u8>,
    lte_ok: Option<bool>,
}
/// Manual readings, for hardware with no sensor.
async fn set_health(
    State(app): State<App>,
    Extension(who): Extension<Operator>,
    Json(h): Json<Health>,
) -> Api {
    app.with(move |n| {
        if let Some(b) = h.battery {
            (n.battery, n.battery_manual) = (b.min(100), true);
        }
        n.lte_ok = h.lte_ok.unwrap_or(n.lte_ok);
        n.tick(now())?;
        n.store_mut()
            .record(&who.0, "entered hardware readings", now())?;
        Ok(Json(json!({ "mode": n.mode() })))
    })
    .await
}
