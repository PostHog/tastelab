use std::path::PathBuf;

use clap::{Parser, Subcommand};
use rmcp::{ServiceExt, transport::stdio};
use tokio_util::sync::CancellationToken;

use tastelab::{
    config::{DEFAULT_PORT, ProjectConfig},
    mcp::TasteLabMcp,
    server::{AppState, bind_loopback, build_router},
    storage::Storage,
};

#[derive(Parser, Debug)]
#[command(
    name = "tastelab",
    version,
    about = "Interactive UI, motion, and copy calibration server for humans and AI coding agents"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Start stdio MCP server + embedded local Web UI
    Mcp {
        #[arg(long)]
        port: Option<u16>,
        #[arg(long)]
        strict_port: bool,
        #[arg(long)]
        no_open: bool,
    },
    /// Start persistent local Streamable HTTP MCP (/mcp) + Web UI daemon
    Serve {
        #[arg(long)]
        port: Option<u16>,
        #[arg(long)]
        strict_port: bool,
        #[arg(long)]
        no_open: bool,
    },
    /// Update tastelab to the latest release
    Update,
    /// Scaffold starter .tastelab/tastelab.toml
    Init {
        #[arg(long)]
        project_dir: Option<PathBuf>,
    },
}

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("[tastelab] error: {err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let cli = Cli::parse();
    if !matches!(cli.command, Commands::Update | Commands::Init { .. }) {
        // Off the hot path: never delays the MCP handshake.
        std::thread::spawn(|| {
            if let Some(tag) = tastelab::update::newer_release() {
                eprintln!(
                    "[tastelab] {tag} is available (you have {}); {}",
                    tastelab::update::CURRENT,
                    tastelab::update::UPDATE_HINT
                );
            }
        });
    }
    let cwd = std::env::current_dir().map_err(|e| format!("failed to read cwd: {e}"))?;

    match cli.command {
        Commands::Init { project_dir } => {
            let target = project_dir.unwrap_or(cwd);
            let storage = Storage::new();
            let toml_path = storage.init_project(&target)?;
            eprintln!("[tastelab] Initialized: {}", toml_path.display());
            Ok(())
        }
        Commands::Update => tastelab::update::run_update(),
        Commands::Mcp {
            port,
            strict_port,
            no_open,
        } => run_mcp_stdio(cwd, port, strict_port, no_open).await,
        Commands::Serve {
            port,
            strict_port,
            no_open,
        } => run_http_daemon(cwd, port, strict_port, no_open).await,
    }
}

fn resolve_preferred_port(project_dir: &std::path::Path, cli_port: Option<u16>) -> u16 {
    if let Some(p) = cli_port {
        return p;
    }
    ProjectConfig::load(project_dir)
        .ok()
        .and_then(|c| c.port)
        .unwrap_or(DEFAULT_PORT)
}

fn spawn_signal_watcher(state: std::sync::Arc<AppState>) {
    tokio::spawn(async move {
        wait_for_shutdown_signal().await;
        state.cancel_all_waiters();
    });
}

async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = signal(SignalKind::terminate()).expect("SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = sigterm.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn run_mcp_stdio(
    project_dir: PathBuf,
    cli_port: Option<u16>,
    strict_port: bool,
    no_open: bool,
) -> Result<(), String> {
    let preferred_port = resolve_preferred_port(&project_dir, cli_port);
    let listener = bind_loopback(preferred_port, strict_port).await?;
    let bound_addr = listener
        .local_addr()
        .map_err(|e| format!("failed to inspect listener address: {e}"))?;

    let shutdown = CancellationToken::new();
    let state = AppState::new(Storage::new(), project_dir, no_open, shutdown.clone());
    let base_url = format!("http://{bound_addr}");
    state.set_base_url(base_url.clone());

    spawn_signal_watcher(state.clone());

    let router = build_router(state.clone(), false);
    let http_shutdown = shutdown.clone();
    let http_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move { http_shutdown.cancelled().await })
            .await;
    });

    eprintln!("[tastelab] Web UI listening on {base_url} (MCP stdio active)");

    let mcp_server = TasteLabMcp::new(state.clone());
    match mcp_server
        .serve_with_ct(stdio(), shutdown.child_token())
        .await
    {
        Ok(running) => {
            let _ = running.waiting().await;
        }
        Err(rmcp::service::ServerInitializeError::Cancelled)
        | Err(rmcp::service::ServerInitializeError::ConnectionClosed(_)) => {}
        Err(e) => {
            state.cancel_all_waiters();
            let _ = http_handle.await;
            return Err(format!("MCP stdio server failed: {e}"));
        }
    }

    state.cancel_all_waiters();
    let _ = http_handle.await;
    Ok(())
}

async fn run_http_daemon(
    project_dir: PathBuf,
    cli_port: Option<u16>,
    strict_port: bool,
    no_open: bool,
) -> Result<(), String> {
    let preferred_port = resolve_preferred_port(&project_dir, cli_port);
    let listener = bind_loopback(preferred_port, strict_port).await?;
    let bound_addr = listener
        .local_addr()
        .map_err(|e| format!("failed to inspect listener address: {e}"))?;

    let shutdown = CancellationToken::new();
    let state = AppState::new(Storage::new(), project_dir, no_open, shutdown.clone());
    let base_url = format!("http://{bound_addr}");
    state.set_base_url(base_url.clone());

    spawn_signal_watcher(state.clone());

    eprintln!("[tastelab] Web UI: {base_url}");
    eprintln!("[tastelab] MCP HTTP: {base_url}/mcp");

    if !no_open {
        let open_url = base_url.clone();
        tokio::task::spawn_blocking(move || {
            let _ = open::that(&open_url);
        });
    }

    let router = build_router(state, true);
    axum::serve(listener, router)
        .with_graceful_shutdown(async move { shutdown.cancelled().await })
        .await
        .map_err(|e| format!("HTTP server error: {e}"))
}
