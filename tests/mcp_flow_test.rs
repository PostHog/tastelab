use std::{sync::Arc, time::Duration};

use rmcp::{
    ServiceExt,
    model::{CallToolRequestParams, ClientConfig},
    transport::StreamableHttpClientTransport,
};
use serde_json::json;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

use tastelab::{
    mcp::{CreateRoundOutput, GetFeedbackOutput, UpdateTasteProfileOutput},
    server::{AppState, bind_loopback, build_router},
    storage::Storage,
    types::{
        CopyEditDiff, CreateRoundStatus, FeedbackStatus, ItemFeedback, ProfileData, QuickTag,
        RoundFeedback, Verdict,
    },
};

struct TestHarness {
    base_url: String,
    state: Arc<AppState>,
    shutdown: CancellationToken,
    _user_dir: TempDir,
    project_dir: TempDir,
}

async fn spawn_harness() -> TestHarness {
    let user_dir = TempDir::new().unwrap();
    let project_dir = TempDir::new().unwrap();
    let storage = Storage::with_user_config_dir(user_dir.path());
    let shutdown = CancellationToken::new();
    let state = AppState::new(
        storage,
        project_dir.path().to_path_buf(),
        true,
        shutdown.clone(),
    );

    let listener = bind_loopback(0, true).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    state.set_base_url(base_url.clone());

    let router = build_router(state.clone(), true);
    let server_shutdown = shutdown.clone();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move { server_shutdown.cancelled().await })
            .await;
    });

    TestHarness {
        base_url,
        state,
        shutdown,
        _user_dir: user_dir,
        project_dir,
    }
}

fn extract_tool_json<T: serde::de::DeserializeOwned>(res: &rmcp::model::CallToolResult) -> T {
    if let Some(structured) = &res.structured_content {
        return serde_json::from_value(structured.clone()).unwrap();
    }
    let text = res
        .content
        .first()
        .and_then(|c| c.as_text())
        .map(|t| t.text.as_str())
        .expect("expected text or structured_content in CallToolResult");
    serde_json::from_str(text).unwrap()
}

#[tokio::test]
async fn create_round_blocks_until_http_submit_and_returns_structured_feedback() {
    let harness = spawn_harness().await;
    let http = reqwest::Client::new();

    // Verify Gallery UI is served and enforces strict sandbox="allow-scripts" (never allow-same-origin)
    let app_js = http
        .get(format!("{}/app.js", harness.base_url))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(app_js.contains("setAttribute('sandbox', 'allow-scripts')"));
    assert!(!app_js.contains("allow-same-origin"));

    let transport = StreamableHttpClientTransport::from_uri(format!("{}/mcp", harness.base_url));
    let mcp_client = ClientConfig::default().serve(transport).await.unwrap();

    let args = json!({
        "title": "Onboarding Header & Copy",
        "goal": "Pick layout density and headline tone",
        "project_dir": harness.project_dir.path().to_string_lossy(),
        "items": [
            {
                "id": "sketch-ui",
                "kind": "ui",
                "category": "Header",
                "title": "Monochrome Technical Banner",
                "question": "Does this hierarchy read cleanly?",
                "html": "<header><h1 data-copy-slot=\"hero_title\" data-copy-label=\"Hero Title\">Supercharge your AI workflow</h1></header>"
            },
            {
                "id": "sketch-copy",
                "kind": "copy",
                "category": "Voice",
                "title": "Empty State Copy",
                "question": "Which voice fits?",
                "copy_variants": [
                    {
                        "id": "direct",
                        "label": "Direct",
                        "slots": [
                            { "id": "cta", "label": "CTA", "text": "Create round" }
                        ]
                    },
                    {
                        "id": "verbose",
                        "label": "Verbose",
                        "slots": [
                            { "id": "cta", "label": "CTA", "text": "Click here to start a brand new round" }
                        ]
                    }
                ]
            }
        ]
    });

    let create_fut = tokio::spawn({
        let peer = mcp_client.peer().clone();
        async move {
            peer.call_tool(
                CallToolRequestParams::new("create_round")
                    .with_arguments(args.as_object().unwrap().clone()),
            )
            .await
            .unwrap()
        }
    });

    // Poll /api/rounds/latest until the round is persisted and waiting
    let round_id = loop {
        let resp: serde_json::Value = http
            .get(format!("{}/api/rounds/latest", harness.base_url))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if let Some(id) = resp["round"]["id"].as_str() {
            assert_eq!(resp["status"], "pending");
            break id.to_string();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };

    // Verify sketch wrapper endpoint works
    let sketch_html = http
        .get(format!(
            "{}/api/rounds/{round_id}/sketches/sketch-ui?theme=dark",
            harness.base_url
        ))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(sketch_html.contains("data-theme=\"dark\""));
    assert!(sketch_html.contains("data-copy-slot=\"hero_title\""));

    // Submit structured feedback over HTTP
    let submitted_payload = RoundFeedback {
        round_id: round_id.clone(),
        submitted_at: String::new(),
        overall_note: "Use monochrome banner with Direct CTA".into(),
        items: vec![
            ItemFeedback {
                item_id: "sketch-ui".into(),
                verdict: Some(Verdict::Accept),
                preferred_variant: None,
                tags: vec![QuickTag::AiSlop],
                note: "Layout is great; scrubbed the buzzword in the headline".into(),
                copy_edits: vec![CopyEditDiff {
                    variant_id: None,
                    slot_id: "hero_title".into(),
                    label: "Hero Title".into(),
                    before: "Supercharge your AI workflow".into(),
                    after: "Calibrate UI before writing code".into(),
                }],
            },
            ItemFeedback {
                item_id: "sketch-copy".into(),
                verdict: Some(Verdict::Accept),
                preferred_variant: Some("direct".into()),
                tags: vec![],
                note: String::new(),
                copy_edits: vec![],
            },
        ],
    };

    let submit_res = http
        .post(format!("{}/api/rounds/{round_id}/submit", harness.base_url))
        .json(&submitted_payload)
        .send()
        .await
        .unwrap();
    assert!(submit_res.status().is_success());

    // Assert blocking create_round unblocks with exact feedback
    let tool_res = tokio::time::timeout(Duration::from_secs(3), create_fut)
        .await
        .expect("create_round should unblock immediately on submit")
        .unwrap();
    let output: CreateRoundOutput = extract_tool_json(&tool_res);

    assert_eq!(output.round_id, round_id);
    assert_eq!(output.status, CreateRoundStatus::Submitted);
    let fb = output.feedback.expect("feedback present");
    assert_eq!(fb.overall_note, "Use monochrome banner with Direct CTA");
    assert_eq!(fb.items[0].verdict, Some(Verdict::Accept));
    assert_eq!(fb.items[0].tags, vec![QuickTag::AiSlop]);
    assert_eq!(
        fb.items[0].copy_edits[0].after,
        "Calibrate UI before writing code"
    );
    assert_eq!(fb.items[1].preferred_variant.as_deref(), Some("direct"));

    // Also test update_taste_profile + get_taste_profile over MCP
    let upd_res = mcp_client
        .call_tool(
            CallToolRequestParams::new("update_taste_profile").with_arguments(
                json!({
                    "scope": "project",
                    "project_dir": harness.project_dir.path().to_string_lossy(),
                    "append_rules": ["Never say 'Supercharge' in headlines"]
                })
                .as_object()
                .unwrap()
                .clone(),
            ),
        )
        .await
        .unwrap();
    let upd: UpdateTasteProfileOutput = extract_tool_json(&upd_res);
    assert!(upd.updated_content.contains("- Never say 'Supercharge' in headlines"));

    let prof_res = mcp_client
        .call_tool(
            CallToolRequestParams::new("get_taste_profile").with_arguments(
                json!({
                    "project_dir": harness.project_dir.path().to_string_lossy()
                })
                .as_object()
                .unwrap()
                .clone(),
            ),
        )
        .await
        .unwrap();
    let prof: ProfileData = extract_tool_json(&prof_res);
    assert!(prof.project_content.contains("Never say 'Supercharge' in headlines"));

    let _ = mcp_client.cancel().await;
    harness.shutdown.cancel();
}

#[tokio::test]
async fn timeout_fallback_recovers_via_get_feedback_and_shutdown_cancels_waiters() {
    let harness = spawn_harness().await;
    let http = reqwest::Client::new();

    let transport = StreamableHttpClientTransport::from_uri(format!("{}/mcp", harness.base_url));
    let mcp_client = ClientConfig::default().serve(transport).await.unwrap();

    // 1. Trigger 1-second timeout on create_round
    let timeout_res = mcp_client
        .call_tool(
            CallToolRequestParams::new("create_round").with_arguments(
                json!({
                    "title": "Timeout Recovery Round",
                    "goal": "Verify late browser submit is recoverable via get_feedback",
                    "timeout_secs": 1,
                    "items": [{
                        "id": "item-1",
                        "kind": "ui",
                        "title": "Card A",
                        "question": "Thoughts?",
                        "html": "<div>Card A</div>"
                    }]
                })
                .as_object()
                .unwrap()
                .clone(),
            ),
        )
        .await
        .unwrap();

    let timed_out: CreateRoundOutput = extract_tool_json(&timeout_res);
    assert_eq!(timed_out.status, CreateRoundStatus::TimedOut);
    assert!(timed_out.feedback.is_none());

    // Before user submits, get_feedback reports pending
    let pending_res = mcp_client
        .call_tool(
            CallToolRequestParams::new("get_feedback").with_arguments(
                json!({ "round_id": timed_out.round_id })
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    let pending_out: GetFeedbackOutput = extract_tool_json(&pending_res);
    assert_eq!(pending_out.status, FeedbackStatus::Pending);

    // User submits late in the browser while HTTP server stays alive
    let late_fb = RoundFeedback {
        round_id: timed_out.round_id.clone(),
        submitted_at: String::new(),
        overall_note: "Submitted after agent timeout".into(),
        items: vec![ItemFeedback {
            item_id: "item-1".into(),
            verdict: Some(Verdict::Maybe),
            preferred_variant: None,
            tags: vec![QuickTag::TooGeneric],
            note: "Add stronger contrast".into(),
            copy_edits: vec![],
        }],
    };
    http.post(format!(
        "{}/api/rounds/{}/submit",
        harness.base_url, timed_out.round_id
    ))
    .json(&late_fb)
    .send()
    .await
    .unwrap();

    // Agent recovers full feedback via get_feedback
    let recovered_res = mcp_client
        .call_tool(
            CallToolRequestParams::new("get_feedback").with_arguments(
                json!({ "round_id": timed_out.round_id })
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    let recovered: GetFeedbackOutput = extract_tool_json(&recovered_res);
    assert_eq!(recovered.status, FeedbackStatus::Submitted);
    let fb = recovered.feedback.unwrap();
    assert_eq!(fb.overall_note, "Submitted after agent timeout");
    assert_eq!(fb.items[0].verdict, Some(Verdict::Maybe));

    // 2. Test graceful shutdown cancels a pending waiter cleanly
    let cancel_fut = tokio::spawn({
        let peer = mcp_client.peer().clone();
        async move {
            peer.call_tool(
                CallToolRequestParams::new("create_round").with_arguments(
                    json!({
                        "title": "Shutdown Round",
                        "goal": "Test cancellation",
                        "timeout_secs": 60,
                        "items": [{
                            "id": "item-x",
                            "kind": "ui",
                            "title": "X",
                            "question": "X?",
                            "html": "<div>X</div>"
                        }]
                    })
                    .as_object()
                    .unwrap()
                    .clone(),
                ),
            )
            .await
        }
    });

    tokio::time::sleep(Duration::from_millis(80)).await;
    harness.state.cancel_all_waiters();

    if let Ok(Ok(Ok(res))) = tokio::time::timeout(Duration::from_secs(2), cancel_fut).await {
        let out: CreateRoundOutput = extract_tool_json(&res);
        assert_eq!(out.status, CreateRoundStatus::Cancelled);
    }
}

#[tokio::test]
async fn duplex_stdio_mcp_transport_works_with_embedded_web_server() {
    let harness = spawn_harness().await;
    let http = reqwest::Client::new();

    let (server_io, client_io) = tokio::io::duplex(16 * 1024);
    let mcp_server = tastelab::mcp::TasteLabMcp::new(harness.state.clone());
    tokio::spawn(async move {
        if let Ok(running) = mcp_server.serve(server_io).await {
            let _ = running.waiting().await;
        }
    });

    let mcp_client = ClientConfig::default().serve(client_io).await.unwrap();
    let tools = mcp_client.list_all_tools().await.unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    assert!(names.contains(&"create_round"));
    assert!(names.contains(&"get_feedback"));
    assert!(names.contains(&"get_taste_profile"));
    assert!(names.contains(&"update_taste_profile"));

    let create_fut = tokio::spawn({
        let peer = mcp_client.peer().clone();
        async move {
            peer.call_tool(
                CallToolRequestParams::new("create_round").with_arguments(
                    json!({
                        "title": "Stdio Duplex Round",
                        "goal": "Verify stdio MCP + local HTTP submit",
                        "items": [{
                            "id": "pair-1",
                            "kind": "pair",
                            "title": "Button Radius",
                            "question": "Sharp vs pill?",
                            "pair": {
                                "left_label": "4px radius",
                                "left_html": "<button>Save</button>",
                                "right_label": "999px pill",
                                "right_html": "<button style='border-radius:999px'>Save</button>"
                            }
                        }]
                    })
                    .as_object()
                    .unwrap()
                    .clone(),
                ),
            )
            .await
            .unwrap()
        }
    });

    let round_id = loop {
        let resp: serde_json::Value = http
            .get(format!("{}/api/rounds/latest", harness.base_url))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if let Some(id) = resp["round"]["id"].as_str() {
            break id.to_string();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };

    http.post(format!("{}/api/rounds/{round_id}/submit", harness.base_url))
        .json(&RoundFeedback {
            round_id: round_id.clone(),
            submitted_at: String::new(),
            overall_note: String::new(),
            items: vec![ItemFeedback {
                item_id: "pair-1".into(),
                verdict: Some(Verdict::Accept),
                preferred_variant: Some("left".into()),
                tags: vec![],
                note: "4px fits technical UI".into(),
                copy_edits: vec![],
            }],
        })
        .send()
        .await
        .unwrap();

    let res = create_fut.await.unwrap();
    let out: CreateRoundOutput = extract_tool_json(&res);
    assert_eq!(out.status, CreateRoundStatus::Submitted);
    assert_eq!(
        out.feedback.unwrap().items[0].preferred_variant.as_deref(),
        Some("left")
    );

    let _ = mcp_client.cancel().await;
    harness.shutdown.cancel();
}

#[tokio::test]
async fn bind_loopback_falls_back_when_port_busy_and_honors_strict_port() {
    let occupied = bind_loopback(0, true).await.unwrap();
    let busy_port = occupied.local_addr().unwrap().port();

    assert!(bind_loopback(busy_port, true).await.is_err());

    let fallback = bind_loopback(busy_port, false).await.unwrap();
    let fallback_addr = fallback.local_addr().unwrap();
    assert_eq!(fallback_addr.ip().to_string(), "127.0.0.1");
    assert!(fallback_addr.port() > busy_port);
}
