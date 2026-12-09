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
    types::{FeedbackStatus, ProfileScope, Round, RoundFeedback},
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

    Sse::new(combined).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keepalive"),
    )
}

#[derive(Serialize)]
pub struct RoundResponse {
    pub round: Option<Round>,
    pub feedback: Option<RoundFeedback>,
    pub status: &'static str,
}

fn status_label(status: FeedbackStatus) -> &'static str {
    match status {
        FeedbackStatus::Pending => "pending",
        FeedbackStatus::Submitted => "submitted",
    }
}

pub async fn latest_round_handler(
    State(state): State<Arc<AppState>>,
) -> Result<Json<RoundResponse>, (StatusCode, String)> {
    let latest_id = state.latest_round_id.read().ok().and_then(|g| g.clone());
    let round_and_dir = if let Some(id) = latest_id {
        let dir = state.project_for_round(&id);
        let round = state
            .storage
            .load_round(&dir, &id)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        round.map(|r| (r, dir))
    } else {
        let dir = state.active_project();
        let round = state
            .storage
            .load_latest_round(&dir)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        round.map(|r| (r, dir))
    };

    let Some((round, dir)) = round_and_dir else {
        return Ok(Json(RoundResponse {
            round: None,
            feedback: None,
            status: "idle",
        }));
    };

    let loaded_fb = state
        .storage
        .load_feedback(&dir, &round.id)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let (status, feedback) = match loaded_fb {
        Some((st, fb)) => (status_label(st), Some(fb)),
        None => ("pending", None),
    };

    Ok(Json(RoundResponse {
        round: Some(round),
        feedback,
        status,
    }))
}

pub async fn get_round_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<RoundResponse>, (StatusCode, String)> {
    let dir = state.project_for_round(&id);
    let round = state
        .storage
        .load_round(&dir, &id)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("round '{id}' not found")))?;

    let loaded_fb = state
        .storage
        .load_feedback(&dir, &id)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let (status, feedback) = match loaded_fb {
        Some((st, fb)) => (status_label(st), Some(fb)),
        None => ("pending", None),
    };

    Ok(Json(RoundResponse {
        round: Some(round),
        feedback,
        status,
    }))
}

#[derive(Deserialize, Default)]
pub struct SketchQuery {
    pub side: Option<String>,
    pub theme: Option<String>,
}

pub async fn get_sketch_handler(
    State(state): State<Arc<AppState>>,
    Path((id, item_id)): Path<(String, String)>,
    Query(query): Query<SketchQuery>,
) -> Result<Response, (StatusCode, String)> {
    let dir = state.project_for_round(&id);
    let raw_html = state
        .storage
        .load_sketch_html(&dir, &id, &item_id, query.side.as_deref())
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                format!("sketch '{item_id}' in round '{id}' not found"),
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

#[derive(Serialize)]
pub struct OkResponse {
    pub ok: bool,
}

pub async fn save_feedback_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(mut payload): Json<RoundFeedback>,
) -> Result<Json<OkResponse>, (StatusCode, String)> {
    payload.round_id = id.clone();
    let dir = state.project_for_round(&id);
    state
        .storage
        .save_draft_feedback(&dir, payload)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(OkResponse { ok: true }))
}

pub async fn submit_round_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(mut payload): Json<RoundFeedback>,
) -> Result<Json<OkResponse>, (StatusCode, String)> {
    payload.round_id = id.clone();
    let dir = state.project_for_round(&id);
    let finalized = state
        .storage
        .submit_feedback(&dir, payload)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    state.complete_waiter(&id, finalized);
    let _ = state
        .events_tx
        .send(SseEvent::RoundSubmitted { round_id: id });

    Ok(Json(OkResponse { ok: true }))
}

pub async fn get_profile_handler(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::types::ProfileData>, (StatusCode, String)> {
    let dir = state.active_project();
    let data = state
        .storage
        .read_profiles(&dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(data))
}

#[derive(Deserialize)]
pub struct PutProfileBody {
    pub content: String,
}

pub async fn put_profile_handler(
    State(state): State<Arc<AppState>>,
    Path(scope_str): Path<String>,
    Json(body): Json<PutProfileBody>,
) -> Result<Json<OkResponse>, (StatusCode, String)> {
    let scope = match scope_str.as_str() {
        "user" => ProfileScope::User,
        "project" => ProfileScope::Project,
        other => {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("unknown profile scope '{other}'; expected 'user' or 'project'"),
            ));
        }
    };
    let dir = state.active_project();
    state
        .storage
        .update_profile(scope, &dir, Some(body.content), None)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let _ = state.events_tx.send(SseEvent::ProfileUpdated { scope });
    Ok(Json(OkResponse { ok: true }))
}
