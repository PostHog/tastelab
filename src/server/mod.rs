pub mod routes;

use std::{
    collections::HashMap,
    net::SocketAddr,
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicUsize, Ordering},
    },
};

use axum::{
    Router,
    routing::{get, post, put},
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use rust_embed::RustEmbed;
use serde::Serialize;
use tokio::{
    net::TcpListener,
    sync::{broadcast, oneshot},
};
use tokio_util::sync::CancellationToken;

use crate::{
    mcp::TasteLabMcp,
    storage::Storage,
    types::{ProfileScope, RoundFeedback},
};

#[derive(RustEmbed)]
#[folder = "web/"]
pub struct WebAssets;

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum SseEvent {
    RoundCreated { round_id: String, title: String },
    RoundSubmitted { round_id: String },
    ProfileUpdated { scope: ProfileScope },
}

impl SseEvent {
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::RoundCreated { .. } => "round_created",
            Self::RoundSubmitted { .. } => "round_submitted",
            Self::ProfileUpdated { .. } => "profile_updated",
        }
    }
}

pub struct AppState {
    pub storage: Storage,
    pub default_project_dir: RwLock<PathBuf>,
    pub round_projects: RwLock<HashMap<String, PathBuf>>,
    pub latest_round_id: RwLock<Option<String>>,
    pub waiters: Mutex<HashMap<String, oneshot::Sender<RoundFeedback>>>,
    pub events_tx: broadcast::Sender<SseEvent>,
    pub sse_clients: Arc<AtomicUsize>,
    pub shutdown: CancellationToken,
    pub no_open: bool,
    pub base_url: OnceLock<String>,
}

impl AppState {
    pub fn new(
        storage: Storage,
        project_dir: PathBuf,
        no_open: bool,
        shutdown: CancellationToken,
    ) -> Arc<Self> {
        let (events_tx, _) = broadcast::channel(64);
        Arc::new(Self {
            storage,
            default_project_dir: RwLock::new(project_dir),
            round_projects: RwLock::new(HashMap::new()),
            latest_round_id: RwLock::new(None),
            waiters: Mutex::new(HashMap::new()),
            events_tx,
            sse_clients: Arc::new(AtomicUsize::new(0)),
            shutdown,
            no_open,
            base_url: OnceLock::new(),
        })
    }

    pub fn set_base_url(&self, url: String) {
        let _ = self.base_url.set(url);
    }

    pub fn base_url(&self) -> String {
        self.base_url
            .get()
            .cloned()
            .unwrap_or_else(|| "http://127.0.0.1:4179".into())
    }

    pub fn set_active_project(&self, dir: PathBuf) {
        if let Ok(mut guard) = self.default_project_dir.write() {
            *guard = dir;
        }
    }

    pub fn active_project(&self) -> PathBuf {
        self.default_project_dir
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
    }

    pub fn project_for_round(&self, round_id: &str) -> PathBuf {
        if let Ok(map) = self.round_projects.read()
            && let Some(dir) = map.get(round_id)
        {
            return dir.clone();
        }
        self.active_project()
    }

    pub fn register_round(
        &self,
        round_id: String,
        project_dir: PathBuf,
        tx: oneshot::Sender<RoundFeedback>,
    ) {
        self.set_active_project(project_dir.clone());
        if let Ok(mut map) = self.round_projects.write() {
            map.insert(round_id.clone(), project_dir);
        }
        if let Ok(mut latest) = self.latest_round_id.write() {
            *latest = Some(round_id.clone());
        }
        if let Ok(mut waiters) = self.waiters.lock() {
            waiters.insert(round_id, tx);
        }
    }

    pub fn remove_waiter(&self, round_id: &str) {
        if let Ok(mut waiters) = self.waiters.lock() {
            waiters.remove(round_id);
        }
    }

    pub fn complete_waiter(&self, round_id: &str, feedback: RoundFeedback) {
        if let Ok(mut waiters) = self.waiters.lock()
            && let Some(tx) = waiters.remove(round_id)
        {
            let _ = tx.send(feedback);
        }
    }

    pub fn cancel_all_waiters(&self) {
        self.shutdown.cancel();
        if let Ok(mut waiters) = self.waiters.lock() {
            waiters.clear();
        }
    }
}

pub struct SseClientGuard(pub Arc<AtomicUsize>);

impl SseClientGuard {
    pub fn acquire(counter: Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::Relaxed);
        Self(counter)
    }
}

impl Drop for SseClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

pub fn build_router(state: Arc<AppState>, mount_http_mcp: bool) -> Router {
    let mut router = Router::new()
        .route("/", get(routes::index_handler))
        .route("/app.js", get(routes::app_js_handler))
        .route("/styles.css", get(routes::styles_css_handler))
        .route("/api/events", get(routes::sse_handler))
        .route("/api/rounds/latest", get(routes::latest_round_handler))
        .route("/api/rounds/{id}", get(routes::get_round_handler))
        .route(
            "/api/rounds/{id}/sketches/{item_id}",
            get(routes::get_sketch_handler),
        )
        .route(
            "/api/rounds/{id}/feedback",
            post(routes::save_feedback_handler),
        )
        .route(
            "/api/rounds/{id}/submit",
            post(routes::submit_round_handler),
        )
        .route("/api/profile", get(routes::get_profile_handler))
        .route("/api/profile/{scope}", put(routes::put_profile_handler))
        .with_state(state.clone());

    if mount_http_mcp {
        let ct = state.shutdown.child_token();
        let mcp_state = state;
        let mcp_service: StreamableHttpService<TasteLabMcp, LocalSessionManager> =
            StreamableHttpService::new(
                move || Ok(TasteLabMcp::new(mcp_state.clone())),
                Arc::new(LocalSessionManager::default()),
                StreamableHttpServerConfig::default().with_cancellation_token(ct),
            );
        router = router.route_service("/mcp", mcp_service);
    }

    router
}

pub async fn bind_loopback(preferred_port: u16, strict_port: bool) -> Result<TcpListener, String> {
    if strict_port || preferred_port == 0 {
        let addr = SocketAddr::from(([127, 0, 0, 1], preferred_port));
        return TcpListener::bind(addr)
            .await
            .map_err(|e| format!("failed to bind {addr}: {e}"));
    }

    let max_offset = 100u16;
    let mut last_err = String::new();
    for offset in 0..=max_offset {
        let Some(port) = preferred_port.checked_add(offset) else {
            break;
        };
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        match TcpListener::bind(addr).await {
            Ok(listener) => return Ok(listener),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(format!(
        "failed to bind 127.0.0.1 starting from port {preferred_port}: {last_err}"
    ))
}
