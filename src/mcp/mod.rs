pub mod instructions;

use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use base64::Engine as _;
use rmcp::{
    ErrorData, Peer, RoleServer, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{
        CallToolResult, ContentBlock, Implementation, ProgressNotificationParam, RequestMetaObject,
        ServerCapabilities, ServerConfig,
    },
    schemars::JsonSchema,
    tool, tool_handler, tool_router,
};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{
    config::ProjectConfig,
    server::{AppState, SseEvent},
    storage::{now_iso8601_utc, session_lineage},
    types::{
        Batch, BatchFeedback, BatchItemInput, NextAction, PresentBatchStatus, Session,
        SessionStatus, Trend,
    },
};

const DEFAULT_TIMEOUT_SECS: u64 = 900;
const KEEPALIVE_SECS: u64 = 15;

#[derive(Serialize, Deserialize, JsonSchema, Debug)]
pub struct PresentBatchInput {
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub parent_index: Option<usize>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub goal: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    pub items: Vec<BatchItemInput>,
    #[serde(default)]
    pub project_dir: Option<String>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug)]
pub struct PresentBatchOutput {
    pub session_id: String,
    pub batch_index: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_index: Option<usize>,
    pub active_lineage: Vec<usize>,
    pub url: String,
    pub status: PresentBatchStatus,
    pub action: Option<NextAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_from: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_step_hint: Option<String>,
    pub feedback: Option<BatchFeedback>,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug)]
pub struct GetSessionInput {
    pub session_id: String,
    #[serde(default)]
    pub project_dir: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug)]
pub struct GetSessionOutput {
    pub session_id: String,
    pub status: SessionStatus,
    pub latest_batch_index: usize,
    pub feedbacks: Vec<BatchFeedback>,
}

#[derive(Clone)]
pub struct TasteLabMcp {
    state: Arc<AppState>,
    tool_router: ToolRouter<Self>,
}

impl TasteLabMcp {
    pub fn new(state: Arc<AppState>) -> Self {
        Self {
            state,
            tool_router: Self::tool_router(),
        }
    }

    async fn resolve_project_dir(
        &self,
        explicit: Option<&str>,
        peer: &Peer<RoleServer>,
    ) -> PathBuf {
        if let Some(dir) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
            let path = PathBuf::from(dir);
            self.state.set_active_project(path.clone());
            return path;
        }

        if let Some(root_path) = try_first_client_root(peer).await {
            self.state.set_active_project(root_path.clone());
            return root_path;
        }

        self.state.active_project()
    }
}

#[expect(deprecated)]
async fn try_first_client_root(peer: &Peer<RoleServer>) -> Option<PathBuf> {
    let advertises_roots = peer
        .peer_info()
        .is_some_and(|info| info.capabilities.roots.is_some());
    if !advertises_roots {
        return None;
    }
    let res = tokio::time::timeout(Duration::from_secs(2), peer.list_roots())
        .await
        .ok()?
        .ok()?;
    let uri = &res.roots.first()?.uri;
    file_uri_to_path(uri)
}

fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let raw = uri.strip_prefix("file://")?;
    let decoded = percent_decode(raw);
    #[cfg(windows)]
    let decoded = decoded.strip_prefix('/').unwrap_or(&decoded).to_string();
    if decoded.is_empty() {
        None
    } else {
        Some(PathBuf::from(decoded))
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn tool_result_with_sketches<T: Serialize>(
    payload: &T,
    feedback: Option<&BatchFeedback>,
) -> Result<CallToolResult, ErrorData> {
    let value = serde_json::to_value(payload)
        .map_err(|e| ErrorData::internal_error(format!("failed to serialize output: {e}"), None))?;
    let mut result = CallToolResult::structured(value);

    if let Some(fb) = feedback {
        for item in &fb.items {
            let Some(path) = item.sketch_image_path.as_deref() else {
                continue;
            };
            if let Ok(bytes) = std::fs::read(path) {
                let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                result.content.push(ContentBlock::text(format!(
                    "User sketch for item '{}' (step {}, {path}):",
                    item.item_id, fb.batch_index
                )));
                result.content.push(ContentBlock::image(b64, "image/png"));
            }
        }
    }

    Ok(result)
}

#[tool_router]
impl TasteLabMcp {
    #[tool(
        description = "Start an open-ended calibration session (omit session_id) or push the next batch of 1..12 items into an existing session_id. Blocks until the human clicks Next batch (continue), Pivot direction (pivot), or Done — build this (finish)."
    )]
    pub async fn present_batch(
        &self,
        Parameters(input): Parameters<PresentBatchInput>,
        meta: RequestMetaObject,
        peer: Peer<RoleServer>,
        request_ct: CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        let project_dir = if let Some(sid) = input.session_id.as_deref() {
            if input.project_dir.is_some() {
                self.resolve_project_dir(input.project_dir.as_deref(), &peer)
                    .await
            } else {
                self.state.project_for_session(sid)
            }
        } else {
            self.resolve_project_dir(input.project_dir.as_deref(), &peer)
                .await
        };

        ProjectConfig::load(&project_dir)
            .map_err(|e| ErrorData::invalid_params(e, None))?;

        let now = now_iso8601_utc();
        let mut session = if let Some(sid) = input.session_id.as_deref() {
            self.state
                .storage
                .load_session(&project_dir, sid)
                .map_err(|e| ErrorData::invalid_params(e, None))?
                .ok_or_else(|| ErrorData::invalid_params(format!("session '{sid}' not found"), None))?
        } else {
            let title = input
                .title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    ErrorData::invalid_params(
                        "'title' is required when starting a new session (no session_id)",
                        None,
                    )
                })?
                .to_string();
            let goal = input
                .goal
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    ErrorData::invalid_params(
                        "'goal' is required when starting a new session (no session_id)",
                        None,
                    )
                })?
                .to_string();
            let short_uuid = Uuid::new_v4().simple().to_string();
            Session {
                id: format!("session-{}", &short_uuid[..10]),
                title,
                goal,
                created_at: now.clone(),
                batches: Vec::new(),
            }
        };

        let batch_index = session.batches.len() + 1;
        let parent_index = if batch_index == 1 {
            None
        } else if let Some(explicit_parent) = input.parent_index {
            if explicit_parent == 0 {
                None
            } else if session.batches.iter().any(|b| b.index == explicit_parent) {
                Some(explicit_parent)
            } else {
                return Err(ErrorData::invalid_params(
                    format!("parent_index {explicit_parent} does not exist in session"),
                    None,
                ));
            }
        } else if let Some(prev) = session.batches.last() {
            match self
                .state
                .storage
                .load_batch_feedback(&project_dir, &session.id, prev.index)
                .ok()
                .flatten()
            {
                Some(fb) if fb.action == Some(NextAction::Branch) => fb.branch_from,
                _ => Some(prev.index),
            }
        } else {
            None
        };

        let batch = Batch {
            index: batch_index,
            parent_index,
            note: input.note.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            created_at: now,
            items: input.items,
        };
        session.batches.push(batch.clone());

        self.state
            .storage
            .save_session_batch(&project_dir, &session, &batch)
            .map_err(|e| ErrorData::invalid_params(e, None))?;

        let session_id = session.id.clone();
        let (tx, mut rx) = oneshot::channel();
        self.state
            .register_batch(session_id.clone(), project_dir, tx);

        let url = format!("{}/?session={}", self.state.base_url(), session_id);
        eprintln!(
            "[tastelab] Session '{}' step {} ready: {url}",
            session.title, batch_index
        );

        let _ = self.state.events_tx.send(SseEvent::BatchCreated {
            session_id: session_id.clone(),
            batch_index,
            title: session.title.clone(),
        });

        if !self.state.no_open && self.state.sse_clients.load(Ordering::Relaxed) == 0 {
            let open_url = url.clone();
            tokio::task::spawn_blocking(move || {
                let _ = open::that(&open_url);
            });
        }

        let timeout_secs = input.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS);
        let timeout_sleep = tokio::time::sleep(Duration::from_secs(timeout_secs));
        tokio::pin!(timeout_sleep);

        let mut keepalive = tokio::time::interval(Duration::from_secs(KEEPALIVE_SECS));
        keepalive.tick().await;

        let progress_token = meta.get_progress_token();
        let mut tick_count: u64 = 0;

        let (status, feedback) = loop {
            tokio::select! {
                res = &mut rx => {
                    match res {
                        Ok(fb) => break (PresentBatchStatus::Submitted, Some(fb)),
                        Err(_) => break (PresentBatchStatus::Cancelled, None),
                    }
                }
                _ = self.state.shutdown.cancelled() => {
                    self.state.remove_waiter(&session_id);
                    break (PresentBatchStatus::Cancelled, None);
                }
                _ = request_ct.cancelled() => {
                    self.state.remove_waiter(&session_id);
                    break (PresentBatchStatus::Cancelled, None);
                }
                _ = &mut timeout_sleep => {
                    self.state.remove_waiter(&session_id);
                    break (PresentBatchStatus::TimedOut, None);
                }
                _ = keepalive.tick() => {
                    tick_count += 1;
                    if let Some(token) = &progress_token {
                        let elapsed = (tick_count * KEEPALIVE_SECS) as f64;
                        let mut param = ProgressNotificationParam::new(token.clone(), elapsed)
                            .with_message(format!("Waiting for human input on step {batch_index} at {url}"));
                        if timeout_secs > 0 {
                            param = param.with_total(timeout_secs as f64);
                        }
                        let _ = peer.notify_progress(param).await;
                    }
                }
            }
        };

        let action = feedback.as_ref().and_then(|f| f.action);
        let branch_from = feedback.as_ref().and_then(|f| f.branch_from);
        let active_lineage = match (action, branch_from) {
            (Some(NextAction::Branch), Some(cp)) => session_lineage(&session, cp),
            (Some(NextAction::Branch), None) => Vec::new(),
            _ => session_lineage(&session, batch_index),
        };
        let next_step_hint = match action {
            Some(NextAction::Continue) => Some(
                "Immediately call present_batch with the same session_id, applying the user's notes, pin_comments, and copy_edits."
                    .into(),
            ),
            Some(NextAction::Pivot) => Some(
                "Leave the current local minimum. Drop high-fidelity polish and zoom out: send rough, low-fidelity structural wireframes (simple monochrome boxes, zero polish) exploring a completely different layout or interaction paradigm, or ask a high-level reference/sketch question."
                    .into(),
            ),
            Some(NextAction::Branch) => Some(match branch_from {
                Some(cp) => format!(
                    "The user rolled back to checkpoint Step {cp} (active_lineage: {active_lineage:?}) to try a different branch. Ignore abandoned steps after Step {cp} and immediately call present_batch with session_id and parent_index: {cp}."
                ),
                None => "The user clicked Start over to begin a brand-new direction from scratch. Ignore earlier branches and immediately call present_batch with session_id and parent_index: 0 (new root branch).".into(),
            }),
            Some(NextAction::Diagnose) => Some(
                "The user dislikes this step but cannot say why. Do not guess a fix. Immediately call present_batch with 3-5 kind:\"pair\" items built from the current step, each varying exactly ONE dimension in two opposite directions (layout/structure, density, color, typography, motion, copy tone, concept). Name the dimension in each title. A pick shows which way that dimension should move; Neither means that dimension is not the problem."
                    .into(),
            ),
            Some(NextAction::Finish) => Some(
                "The user is happy with this direction. Exit the TasteLab loop and implement it in the repository."
                    .into(),
            ),
            None => None,
        };
        let trend_hint = match feedback.as_ref().and_then(|f| f.trend) {
            Some(Trend::Warmer) => Some("Compared to the previous step, the user says this one is WARMER (closer): keep moving in the same direction."),
            Some(Trend::Colder) => Some("Compared to the previous step, the user says this one is COLDER (further): undo the last change and try a different move."),
            Some(Trend::Same) => Some("Compared to the previous step, the user sees no real difference: make a bolder change."),
            None => None,
        };
        let next_step_hint = match (next_step_hint, trend_hint) {
            (Some(h), Some(t)) => Some(format!("{t} {h}")),
            (h, _) => h,
        };
        let output = PresentBatchOutput {
            session_id,
            batch_index,
            parent_index,
            active_lineage,
            url,
            status,
            action,
            branch_from,
            next_step_hint,
            feedback,
        };
        tool_result_with_sketches(&output, output.feedback.as_ref())
    }

    #[tool(
        description = "Read a session's status and all batch feedback without blocking (useful if present_batch timed out or reconnected)."
    )]
    pub async fn get_session(
        &self,
        Parameters(input): Parameters<GetSessionInput>,
        peer: Peer<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let project_dir = if input.project_dir.is_some() {
            self.resolve_project_dir(input.project_dir.as_deref(), &peer)
                .await
        } else {
            self.state.project_for_session(&input.session_id)
        };

        let session = self
            .state
            .storage
            .load_session(&project_dir, &input.session_id)
            .map_err(|e| ErrorData::invalid_params(e, None))?
            .ok_or_else(|| {
                ErrorData::invalid_params(format!("session '{}' not found", input.session_id), None)
            })?;

        let status = self
            .state
            .storage
            .derive_session_status(&project_dir, &session)
            .map_err(|e| ErrorData::internal_error(e, None))?;
        let feedbacks = self
            .state
            .storage
            .load_all_feedback(&project_dir, &session)
            .map_err(|e| ErrorData::internal_error(e, None))?;
        let latest_batch_index = session.batches.last().map(|b| b.index).unwrap_or(0);
        let latest_fb = feedbacks.last().cloned();

        let output = GetSessionOutput {
            session_id: input.session_id,
            status,
            latest_batch_index,
            feedbacks,
        };
        tool_result_with_sketches(&output, latest_fb.as_ref())
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for TasteLabMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("tastelab", env!("CARGO_PKG_VERSION")))
            .with_instructions(instructions::SERVER_INSTRUCTIONS)
    }
}
