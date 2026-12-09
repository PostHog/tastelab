pub mod instructions;

use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use rmcp::{
    ErrorData, Json, Peer, RoleServer, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{
        Implementation, ProgressNotificationParam, RequestMetaObject, ServerCapabilities,
        ServerConfig,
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
    storage::now_iso8601_utc,
    types::{
        CreateRoundStatus, FeedbackStatus, ProfileData, ProfileScope, Round, RoundFeedback,
        RoundItemInput,
    },
};

const DEFAULT_TIMEOUT_SECS: u64 = 900;
const KEEPALIVE_SECS: u64 = 15;

#[derive(Serialize, Deserialize, JsonSchema, Debug)]
pub struct CreateRoundInput {
    pub title: String,
    pub goal: String,
    pub items: Vec<RoundItemInput>,
    #[serde(default)]
    pub project_dir: Option<String>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug)]
pub struct CreateRoundOutput {
    pub round_id: String,
    pub url: String,
    pub status: CreateRoundStatus,
    pub feedback: Option<RoundFeedback>,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug)]
pub struct GetFeedbackInput {
    pub round_id: String,
    #[serde(default)]
    pub project_dir: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug)]
pub struct GetFeedbackOutput {
    pub round_id: String,
    pub status: FeedbackStatus,
    pub feedback: Option<RoundFeedback>,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug, Default)]
pub struct GetTasteProfileInput {
    #[serde(default)]
    pub project_dir: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug)]
pub struct UpdateTasteProfileInput {
    pub scope: ProfileScope,
    #[serde(default)]
    pub project_dir: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub append_rules: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug)]
pub struct UpdateTasteProfileOutput {
    pub scope: ProfileScope,
    pub path: String,
    pub updated_content: String,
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

#[tool_router]
impl TasteLabMcp {
    #[tool(
        description = "Create an interactive browser calibration round with 1..12 HTML/CSS/JS sketches, copy variants, pairs, or localhost URLs, and wait until the user submits structured feedback."
    )]
    pub async fn create_round(
        &self,
        Parameters(input): Parameters<CreateRoundInput>,
        meta: RequestMetaObject,
        peer: Peer<RoleServer>,
        request_ct: CancellationToken,
    ) -> Result<Json<CreateRoundOutput>, ErrorData> {
        let project_dir = self
            .resolve_project_dir(input.project_dir.as_deref(), &peer)
            .await;

        ProjectConfig::load(&project_dir)
            .map_err(|e| ErrorData::invalid_params(e, None))?;

        let short_uuid = Uuid::new_v4().simple().to_string();
        let round_id = format!("round-{}", &short_uuid[..10]);
        let round = Round {
            id: round_id.clone(),
            title: input.title.clone(),
            goal: input.goal,
            created_at: now_iso8601_utc(),
            items: input.items,
        };

        self.state
            .storage
            .save_round(&project_dir, &round)
            .map_err(|e| ErrorData::invalid_params(e, None))?;

        let (tx, mut rx) = oneshot::channel();
        self.state
            .register_round(round_id.clone(), project_dir, tx);

        let url = format!("{}/?round={}", self.state.base_url(), round_id);
        eprintln!("[tastelab] Round '{title}' ready: {url}", title = input.title);

        let _ = self.state.events_tx.send(SseEvent::RoundCreated {
            round_id: round_id.clone(),
            title: input.title,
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
                        Ok(fb) => break (CreateRoundStatus::Submitted, Some(fb)),
                        Err(_) => break (CreateRoundStatus::Cancelled, None),
                    }
                }
                _ = self.state.shutdown.cancelled() => {
                    self.state.remove_waiter(&round_id);
                    break (CreateRoundStatus::Cancelled, None);
                }
                _ = request_ct.cancelled() => {
                    self.state.remove_waiter(&round_id);
                    break (CreateRoundStatus::Cancelled, None);
                }
                _ = &mut timeout_sleep => {
                    self.state.remove_waiter(&round_id);
                    break (CreateRoundStatus::TimedOut, None);
                }
                _ = keepalive.tick() => {
                    tick_count += 1;
                    if let Some(token) = &progress_token {
                        let elapsed = (tick_count * KEEPALIVE_SECS) as f64;
                        let mut param = ProgressNotificationParam::new(token.clone(), elapsed)
                            .with_message(format!("Waiting for human review at {url}"));
                        if timeout_secs > 0 {
                            param = param.with_total(timeout_secs as f64);
                        }
                        let _ = peer.notify_progress(param).await;
                    }
                }
            }
        };

        Ok(Json(CreateRoundOutput {
            round_id,
            url,
            status,
            feedback,
        }))
    }

    #[tool(
        description = "Read the latest draft or submitted feedback for a round_id without blocking (useful if create_round timed out or reconnected)."
    )]
    pub async fn get_feedback(
        &self,
        Parameters(input): Parameters<GetFeedbackInput>,
        peer: Peer<RoleServer>,
    ) -> Result<Json<GetFeedbackOutput>, ErrorData> {
        let project_dir = if input.project_dir.is_some() {
            self.resolve_project_dir(input.project_dir.as_deref(), &peer)
                .await
        } else {
            self.state.project_for_round(&input.round_id)
        };

        let loaded = self
            .state
            .storage
            .load_feedback(&project_dir, &input.round_id)
            .map_err(|e| ErrorData::invalid_params(e, None))?;

        let (status, feedback) = match loaded {
            Some((st, fb)) => (st, Some(fb)),
            None => (FeedbackStatus::Pending, None),
        };

        Ok(Json(GetFeedbackOutput {
            round_id: input.round_id,
            status,
            feedback,
        }))
    }

    #[tool(
        description = "Read both user-level (~/.config/tastelab/taste.md) and project-level (<project>/.tastelab/taste.md) taste profiles."
    )]
    pub async fn get_taste_profile(
        &self,
        Parameters(input): Parameters<GetTasteProfileInput>,
        peer: Peer<RoleServer>,
    ) -> Result<Json<ProfileData>, ErrorData> {
        let project_dir = self
            .resolve_project_dir(input.project_dir.as_deref(), &peer)
            .await;
        let data = self
            .state
            .storage
            .read_profiles(&project_dir)
            .map_err(|e| ErrorData::internal_error(e, None))?;
        Ok(Json(data))
    }

    #[tool(
        description = "Update user-level or project-level taste.md via full Markdown replacement ('content') or deduped bullet additions ('append_rules')."
    )]
    pub async fn update_taste_profile(
        &self,
        Parameters(input): Parameters<UpdateTasteProfileInput>,
        peer: Peer<RoleServer>,
    ) -> Result<Json<UpdateTasteProfileOutput>, ErrorData> {
        let project_dir = self
            .resolve_project_dir(input.project_dir.as_deref(), &peer)
            .await;
        let (path, updated_content) = self
            .state
            .storage
            .update_profile(input.scope, &project_dir, input.content, input.append_rules)
            .map_err(|e| ErrorData::invalid_params(e, None))?;

        let _ = self.state.events_tx.send(SseEvent::ProfileUpdated {
            scope: input.scope,
        });

        Ok(Json(UpdateTasteProfileOutput {
            scope: input.scope,
            path: path.to_string_lossy().into_owned(),
            updated_content,
        }))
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
