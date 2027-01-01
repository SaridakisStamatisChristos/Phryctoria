//! Web interface of the 112 side: intake for units, and the call takers' desk.

use crate::{
    api::{self, Operators, HTML, JS},
    centre::Centre,
    envelope::verify_hello,
    error::ApiError,
    now,
    sos::ReportId,
    view,
    wire::{hex, unhex},
};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode},
    middleware,
    routing::{get, post},
    Extension, Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct App(Arc<Mutex<Centre>>);
impl App {
    async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Centre) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        api::blocking(self.0.clone(), f).await
    }
}

/// Interface for units: signed requests only, no login.
pub fn intake(centre: Arc<Mutex<Centre>>) -> Router {
    Router::new()
        .route("/v1/ping", get(|| async { StatusCode::NO_CONTENT }))
        .route("/v1/reports", post(receive))
        .route("/v1/receipts", get(receipts))
        .layer(DefaultBodyLimit::max(2048))
        .layer(middleware::from_fn(api::protect))
        .with_state(App(centre))
}
async fn receive(State(app): State<App>, body: Bytes) -> Result<Vec<u8>, ApiError> {
    app.with(move |c| c.receive(&body, now())).await
}
#[derive(Deserialize)]
struct Since {
    since: i64,
}
async fn receipts(
    State(app): State<App>,
    Query(q): Query<Since>,
    h: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let hello = h
        .get("x-unit")
        .and_then(|v| v.to_str().ok())
        .and_then(unhex)
        .ok_or(ApiError::Denied)?;
    app.with(move |c| {
        verify_hello(&hello, &c.ring, now()).map_err(|_| ApiError::Denied)?;
        let (next, list) = c.store().receipts_since(q.since, 200)?;
        Ok(Json(
            json!({ "next": next, "receipts": list.iter().map(|b| hex(b)).collect::<Vec<_>>() }),
        ))
    })
    .await
}

/// Interface for call takers.
pub fn desk(centre: Arc<Mutex<Centre>>, operators: Operators) -> Router {
    let private = Router::new()
        .route("/api/snapshot", get(snapshot))
        .route("/api/reports/{id}/answer", post(answer))
        .layer(middleware::from_fn_with_state(
            operators,
            api::require_operator,
        ));
    Router::new()
        .route(
            "/",
            get(api::asset(HTML, include_str!("../web/console.html"))),
        )
        .route(
            "/console.js",
            get(api::asset(JS, include_str!("../web/console.js"))),
        )
        .merge(api::shared_assets())
        .merge(private)
        .layer(DefaultBodyLimit::max(4096))
        .layer(middleware::from_fn(api::protect))
        .with_state(App(centre))
}
async fn snapshot(
    State(app): State<App>,
    Extension(who): Extension<api::Operator>,
) -> Result<Json<Value>, ApiError> {
    app.with(move |c| Ok(Json(view::desk(c, &who.0, now())?)))
        .await
}
async fn answer(
    State(app): State<App>,
    Extension(who): Extension<api::Operator>,
    Path(id): Path<String>,
    Json(a): Json<api::Answer>,
) -> Result<Json<Value>, ApiError> {
    let id = ReportId::parse(&id).ok_or(ApiError::NotFound)?;
    app.with(move |c| {
        let t = now();
        let first = c.answer(id, &who.0, &a.note(), t)?;
        c.store_mut().record(&who.0, &format!("answered {id}"), t)?;
        Ok(Json(json!({ "recorded": first })))
    })
    .await
}
