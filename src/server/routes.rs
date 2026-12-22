use std::{convert::Infallible, sync::Arc, time::Duration};

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures::stream::{self, Stream, StreamExt};
use serde::{Deserialize, Serialize};
use tokio_stream::wrappers::BroadcastStream;

use crate::{
    server::{AppState, SseClientGuard, SseEvent, WebAssets},
    theme::wrap_sketch_html,
    types::{BatchFeedback, NextAction, Session, SessionStatus},
};

fn embedded_asset(path: &str, content_type: &'static str) -> Response {
    match WebAssets::get(path) {
        Some(file) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, content_type),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            file.data.into_owned(),
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "asset not found").into_response(),
    }
}

pub async fn index_handler() -> Response {
    embedded_asset("index.html", "text/html; charset=utf-8")
}

pub async fn app_js_handler() -> Response {
    embedded_asset("app.js", "application/javascript; charset=utf-8")
}

pub async fn styles_css_handler() -> Response {
    embedded_asset("styles.css", "text/css; charset=utf-8")
}

pub async fn quill_css_handler() -> Response {
    embedded_asset("quill.css", "text/css; charset=utf-8")
}

pub async fn sse_handler(
    State(state): State<Arc<AppState>>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let guard = SseClientGuard::acquire(state.sse_clients.clone());
    let rx = state.events_tx.subscribe();

    let initial = stream::once(async { Ok(Event::default().comment("connected")) });
    let updates = BroadcastStream::new(rx).filter_map(|msg| async move {
        let ev = msg.ok()?;
        let data = serde_json::to_string(&ev).ok()?;
        Some(Ok(Event::default().event(ev.event_name()).data(data)))
    });

    let combined = initial.chain(updates).map(move |item| {
        let _keep_alive_guard = &guard;
        item
    });

    let combined = combined.take_until(state.shutdown.clone().cancelled_owned());
    Sse::new(combined).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keepalive"),
    )
}

#[derive(Serialize)]
pub struct SessionResponse {
    pub session: Option<Session>,
    pub feedbacks: Vec<BatchFeedback>,
    pub status: &'static str,
}

fn status_label(status: SessionStatus) -> &'static str {
    match status {
        SessionStatus::Pending => "pending",
        SessionStatus::Generating => "generating",
        SessionStatus::Finished => "finished",
    }
}

pub async fn latest_session_handler(
    State(state): State<Arc<AppState>>,
) -> Result<Json<SessionResponse>, (StatusCode, String)> {
    let latest_id = state.latest_session_id.read().ok().and_then(|g| g.clone());
    let session_and_dir = if let Some(id) = latest_id {
        let dir = state.project_for_session(&id);
        let session = state
            .storage
            .load_session(&dir, &id)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        session.map(|s| (s, dir))
    } else {
        let dir = state.active_project();
        let session = state
            .storage
            .load_latest_session(&dir)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        session.map(|s| (s, dir))
    };

    let Some((session, dir)) = session_and_dir else {
        return Ok(Json(SessionResponse {
            session: None,
            feedbacks: Vec::new(),
            status: "idle",
        }));
    };

    let feedbacks = state
        .storage
        .load_all_feedback(&dir, &session)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let status = state
        .storage
        .derive_session_status(&dir, &session)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(SessionResponse {
        session: Some(session),
        feedbacks,
        status: status_label(status),
    }))
}

pub async fn get_session_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<SessionResponse>, (StatusCode, String)> {
    let dir = state.project_for_session(&id);
    let session = state
        .storage
        .load_session(&dir, &id)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("session '{id}' not found")))?;

    let feedbacks = state
        .storage
        .load_all_feedback(&dir, &session)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let status = state
        .storage
        .derive_session_status(&dir, &session)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(SessionResponse {
        session: Some(session),
        feedbacks,
        status: status_label(status),
    }))
}

#[derive(Deserialize, Default)]
pub struct SketchQuery {
    pub side: Option<String>,
    pub theme: Option<String>,
}

pub async fn get_sketch_handler(
    State(state): State<Arc<AppState>>,
    Path((id, batch_index, item_id)): Path<(String, usize, String)>,
    Query(query): Query<SketchQuery>,
) -> Result<Response, (StatusCode, String)> {
    let dir = state.project_for_session(&id);
    let raw_html = state
        .storage
        .load_sketch_html(&dir, &id, batch_index, &item_id, query.side.as_deref())
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                format!("sketch '{item_id}' in session '{id}' batch {batch_index} not found"),
            )
        })?;

    let theme = query.theme.as_deref().unwrap_or("light");
    let wrapped = wrap_sketch_html(&dir, &item_id, query.side.as_deref(), theme, &raw_html)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        wrapped,
    )
        .into_response())
}

pub async fn get_drawing_handler(
    State(state): State<Arc<AppState>>,
    Path((id, batch_index, item_id)): Path<(String, usize, String)>,
) -> Result<Response, (StatusCode, String)> {
    let dir = state.project_for_session(&id);
    let bytes = state
        .storage
        .load_drawing(&dir, &id, batch_index, &item_id)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                format!("drawing '{item_id}' in session '{id}' batch {batch_index} not found"),
            )
        })?;

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        bytes,
    )
        .into_response())
}

#[derive(Serialize)]
pub struct OkResponse {
    pub ok: bool,
}

pub async fn save_feedback_handler(
    State(state): State<Arc<AppState>>,
    Path((id, batch_index)): Path<(String, usize)>,
    Json(mut payload): Json<BatchFeedback>,
) -> Result<Json<OkResponse>, (StatusCode, String)> {
    payload.session_id = id.clone();
    payload.batch_index = batch_index;
    let dir = state.project_for_session(&id);
    state
        .storage
        .save_draft_feedback(&dir, payload)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(OkResponse { ok: true }))
}

pub async fn submit_batch_handler(
    State(state): State<Arc<AppState>>,
    Path((id, batch_index)): Path<(String, usize)>,
    Json(mut payload): Json<BatchFeedback>,
) -> Result<Json<OkResponse>, (StatusCode, String)> {
    payload.session_id = id.clone();
    payload.batch_index = batch_index;
    let dir = state.project_for_session(&id);
    let finalized = state
        .storage
        .submit_feedback(&dir, payload)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    let action = finalized.action;
    state.complete_waiter(&id, finalized);
    let _ = state.events_tx.send(SseEvent::BatchSubmitted {
        session_id: id,
        batch_index,
        action,
    });

    Ok(Json(OkResponse { ok: true }))
}

#[derive(Deserialize)]
pub struct BranchRequest {
    #[serde(default)]
    pub branch_from: Option<usize>,
    #[serde(default)]
    pub note: String,
}

pub async fn branch_session_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<BranchRequest>,
) -> Result<Json<OkResponse>, (StatusCode, String)> {
    let dir = state.project_for_session(&id);
    let session = state
        .storage
        .load_session(&dir, &id)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("session '{id}' not found")))?;

    if let Some(target) = body.branch_from
        && !session.batches.iter().any(|b| b.index == target)
    {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("checkpoint step {target} not found in session '{id}'"),
        ));
    }

    let latest_index = session
        .batches
        .last()
        .map(|b| b.index)
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "session has no batches".to_string()))?;

    let mut fb = state
        .storage
        .load_batch_feedback(&dir, &id, latest_index)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
        .unwrap_or(BatchFeedback {
            session_id: id.clone(),
            batch_index: latest_index,
            submitted_at: String::new(),
            action: None,
            branch_from: None,
            trend: None,
            overall_note: String::new(),
            items: Vec::new(),
        });

    fb.action = Some(NextAction::Branch);
    fb.branch_from = body.branch_from;
    fb.overall_note = body.note;

    let finalized = state
        .storage
        .submit_feedback(&dir, fb)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    state.complete_waiter(&id, finalized);
    let _ = state.events_tx.send(SseEvent::BatchSubmitted {
        session_id: id,
        batch_index: latest_index,
        action: Some(NextAction::Branch),
    });

    Ok(Json(OkResponse { ok: true }))
}

#[derive(Serialize)]
pub struct TelemetryResponse {
    /// None: not asked yet. Always Some(false) when the environment opts out.
    pub consent: Option<bool>,
    pub anon_id: String,
    pub app_version: &'static str,
    pub disabled_by_env: bool,
}

fn telemetry_response() -> TelemetryResponse {
    let settings = crate::telemetry::load();
    let disabled = crate::telemetry::disabled_by_env();
    TelemetryResponse {
        consent: if disabled { Some(false) } else { settings.consent },
        anon_id: settings.anon_id,
        app_version: env!("CARGO_PKG_VERSION"),
        disabled_by_env: disabled,
    }
}

#[derive(Serialize)]
pub struct VersionResponse {
    current: &'static str,
    /// A newer release tag, or null when up to date, offline or opted out.
    latest: Option<String>,
}

pub async fn version_handler() -> Json<VersionResponse> {
    let latest = tokio::task::spawn_blocking(crate::update::newer_release)
        .await
        .ok()
        .flatten();
    Json(VersionResponse { current: crate::update::CURRENT, latest })
}

pub async fn get_telemetry_handler() -> Json<TelemetryResponse> {
    Json(telemetry_response())
}

#[derive(Deserialize)]
pub struct TelemetryConsent {
    pub consent: bool,
}

pub async fn set_telemetry_handler(
    Json(body): Json<TelemetryConsent>,
) -> Result<Json<TelemetryResponse>, (StatusCode, String)> {
    let mut settings = crate::telemetry::load();
    settings.consent = Some(body.consent);
    crate::telemetry::save(&settings).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(telemetry_response()))
}
