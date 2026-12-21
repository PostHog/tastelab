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
    extract::DefaultBodyLimit,
    routing::{get, post},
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
    types::{BatchFeedback, NextAction},
};

#[derive(RustEmbed)]
#[folder = "web/"]
pub struct WebAssets;

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum SseEvent {
    BatchCreated {
        session_id: String,
        batch_index: usize,
        title: String,
    },
    BatchSubmitted {
        session_id: String,
        batch_index: usize,
        action: Option<NextAction>,
    },
}

impl SseEvent {
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::BatchCreated { .. } => "batch_created",
            Self::BatchSubmitted { .. } => "batch_submitted",
        }
    }
}

pub struct AppState {
    pub storage: Storage,
    pub default_project_dir: RwLock<PathBuf>,
    pub session_projects: RwLock<HashMap<String, PathBuf>>,
    pub latest_session_id: RwLock<Option<String>>,
    pub waiters: Mutex<HashMap<String, oneshot::Sender<BatchFeedback>>>,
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
            session_projects: RwLock::new(HashMap::new()),
            latest_session_id: RwLock::new(None),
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

    pub fn project_for_session(&self, session_id: &str) -> PathBuf {
        if let Ok(map) = self.session_projects.read()
            && let Some(dir) = map.get(session_id)
        {
            return dir.clone();
        }
        self.active_project()
    }

    pub fn register_batch(
        &self,
        session_id: String,
        project_dir: PathBuf,
        tx: oneshot::Sender<BatchFeedback>,
    ) {
        self.set_active_project(project_dir.clone());
        if let Ok(mut map) = self.session_projects.write() {
            map.insert(session_id.clone(), project_dir);
        }
        if let Ok(mut latest) = self.latest_session_id.write() {
            *latest = Some(session_id.clone());
        }
        if let Ok(mut waiters) = self.waiters.lock() {
            waiters.insert(session_id, tx);
        }
    }

    pub fn remove_waiter(&self, session_id: &str) {
        if let Ok(mut waiters) = self.waiters.lock() {
            waiters.remove(session_id);
        }
    }

    pub fn complete_waiter(&self, session_id: &str, feedback: BatchFeedback) {
        if let Ok(mut waiters) = self.waiters.lock()
            && let Some(tx) = waiters.remove(session_id)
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
        .route("/quill.css", get(routes::quill_css_handler))
        .route("/api/version", get(routes::version_handler))
        .route("/api/events", get(routes::sse_handler))
        .route("/api/sessions/latest", get(routes::latest_session_handler))
        .route("/api/sessions/{id}", get(routes::get_session_handler))
        .route(
            "/api/sessions/{id}/batches/{batch_index}/sketches/{item_id}",
            get(routes::get_sketch_handler),
        )
        .route(
            "/api/sessions/{id}/batches/{batch_index}/drawings/{item_id}",
            get(routes::get_drawing_handler),
        )
        .route(
            "/api/sessions/{id}/batches/{batch_index}/feedback",
            post(routes::save_feedback_handler).layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route(
            "/api/sessions/{id}/batches/{batch_index}/submit",
            post(routes::submit_batch_handler).layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route("/api/sessions/{id}/branch", post(routes::branch_session_handler))
        .route(
            "/api/telemetry",
            get(routes::get_telemetry_handler).post(routes::set_telemetry_handler),
        )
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
