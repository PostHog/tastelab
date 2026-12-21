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
    mcp::{GetSessionOutput, PresentBatchOutput},
    server::{AppState, bind_loopback, build_router},
    storage::Storage,
    types::{
        BatchFeedback, CopyEditDiff, ItemFeedback, NextAction, PinComment, PresentBatchStatus,
        QuickTag, SessionStatus, Trend, Verdict,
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

fn empty_item(item_id: &str) -> ItemFeedback {
    ItemFeedback {
        item_id: item_id.into(),
        verdict: None,
        preferred_variant: None,
        tags: vec![],
        note: String::new(),
        copy_edits: vec![],
        pin_comments: vec![],
        selected_options: vec![],
        spectrum_value: None,
        answer: String::new(),
        sketch_image_path: None,
        sketch_data_url: None,
    }
}

async fn wait_for_batch(http: &reqwest::Client, base_url: &str, expected_batch: usize) -> String {
    loop {
        let resp: serde_json::Value = http
            .get(format!("{base_url}/api/sessions/latest"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if let Some(id) = resp["session"]["id"].as_str()
            && resp["session"]["batches"].as_array().map(|a| a.len()) == Some(expected_batch)
        {
            return id.to_string();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn multi_step_session_hillclimbs_from_question_to_finished_sketch() {
    let harness = spawn_harness().await;
    let http = reqwest::Client::new();

    let app_js = http
        .get(format!("{}/app.js", harness.base_url))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(app_js.contains("sandbox: 'allow-scripts'"));
    assert!(!app_js.contains("allow-same-origin"));

    let transport = StreamableHttpClientTransport::from_uri(format!("{}/mcp", harness.base_url));
    let mcp_client = ClientConfig::default().serve(transport).await.unwrap();

    // Step 1: calibration question + sketchpad
    const TINY_PNG_B64: &str =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let step1_args = json!({
        "title": "Onboarding Flow",
        "goal": "Hill-climb toward a fast, technical onboarding page",
        "project_dir": harness.project_dir.path().to_string_lossy(),
        "items": [
            {
                "id": "refs",
                "kind": "question",
                "title": "References",
                "question": "Which onboarding flows felt great?",
                "response": { "kind": "text", "placeholder": "e.g. Linear" }
            },
            {
                "id": "wireframe",
                "kind": "question",
                "title": "Rough layout",
                "question": "Sketch what you picture",
                "response": { "kind": "sketch" }
            }
        ]
    });

    let step1_fut = tokio::spawn({
        let peer = mcp_client.peer().clone();
        async move {
            peer.call_tool(
                CallToolRequestParams::new("present_batch")
                    .with_arguments(step1_args.as_object().unwrap().clone()),
            )
            .await
            .unwrap()
        }
    });

    let session_id = wait_for_batch(&http, &harness.base_url, 1).await;

    // Reject non-PNG sketch data
    let bad = http
        .post(format!(
            "{}/api/sessions/{session_id}/batches/1/feedback",
            harness.base_url
        ))
        .json(&BatchFeedback {
            session_id: session_id.clone(),
            batch_index: 1,
            submitted_at: String::new(),
            action: None,
            branch_from: None,
            trend: None,
            overall_note: String::new(),
            items: vec![ItemFeedback {
                sketch_data_url: Some("data:image/png;base64,bm90LWEtcG5n".into()),
                ..empty_item("wireframe")
            }],
        })
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), reqwest::StatusCode::BAD_REQUEST);

    // Submit step 1 with action = continue
    let submit1 = http
        .post(format!(
            "{}/api/sessions/{session_id}/batches/1/submit",
            harness.base_url
        ))
        .json(&BatchFeedback {
            session_id: session_id.clone(),
            batch_index: 1,
            submitted_at: String::new(),
            action: Some(NextAction::Continue),
            branch_from: None,
            trend: None,
            overall_note: "Skip multi-step wizard".into(),
            items: vec![
                ItemFeedback {
                    answer: "Linear setup".into(),
                    ..empty_item("refs")
                },
                ItemFeedback {
                    answer: "Split screen".into(),
                    sketch_data_url: Some(format!("data:image/png;base64,{TINY_PNG_B64}")),
                    ..empty_item("wireframe")
                },
            ],
        })
        .send()
        .await
        .unwrap();
    assert!(submit1.status().is_success());

    let step1_res = tokio::time::timeout(Duration::from_secs(3), step1_fut)
        .await
        .unwrap()
        .unwrap();
    let step1_out: PresentBatchOutput = extract_tool_json(&step1_res);
    assert_eq!(step1_out.session_id, session_id);
    assert_eq!(step1_out.batch_index, 1);
    assert_eq!(step1_out.status, PresentBatchStatus::Submitted);
    assert_eq!(step1_out.action, Some(NextAction::Continue));

    let img = step1_res
        .content
        .iter()
        .find_map(|c| c.as_image())
        .expect("PNG sketch should be returned as MCP ImageContent");
    assert_eq!(img.mime_type, "image/png");
    assert_eq!(img.data, TINY_PNG_B64);

    // Session status between batches is "generating"
    let mid_state: serde_json::Value = http
        .get(format!("{}/api/sessions/{session_id}", harness.base_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(mid_state["status"], "generating");

    // Step 2: agent pushes UI sketch into the SAME session_id
    let step2_args = json!({
        "session_id": session_id,
        "note": "Built a split-screen setup inspired by Linear and your sketch",
        "items": [{
            "id": "split-ui",
            "kind": "ui",
            "title": "Split-Screen Setup",
            "question": "Ready to build this?",
            "html": "<h1 data-copy-slot=\"title\">Welcome</h1>"
        }]
    });

    let step2_fut = tokio::spawn({
        let peer = mcp_client.peer().clone();
        async move {
            peer.call_tool(
                CallToolRequestParams::new("present_batch")
                    .with_arguments(step2_args.as_object().unwrap().clone()),
            )
            .await
            .unwrap()
        }
    });

    let same_id = wait_for_batch(&http, &harness.base_url, 2).await;
    assert_eq!(same_id, session_id);

    // Verify sketch wrapper serves batch 2 HTML
    let sketch_html = http
        .get(format!(
            "{}/api/sessions/{session_id}/batches/2/sketches/split-ui?theme=dark",
            harness.base_url
        ))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(sketch_html.contains("data-theme=\"dark\""));
    assert!(sketch_html.contains("data-copy-slot=\"title\""));
    assert!(sketch_html.contains("tastelab:pin_click"));

    // User clicks "Done — build this" (finish) with inline copy edit + spatial pin comment
    let submit2 = http
        .post(format!(
            "{}/api/sessions/{session_id}/batches/2/submit",
            harness.base_url
        ))
        .json(&BatchFeedback {
            session_id: session_id.clone(),
            batch_index: 2,
            submitted_at: String::new(),
            action: Some(NextAction::Finish),
            branch_from: None,
            trend: None,
            overall_note: "Ship it".into(),
            items: vec![ItemFeedback {
                verdict: Some(Verdict::Accept),
                tags: vec![QuickTag::AiSlop],
                copy_edits: vec![CopyEditDiff {
                    variant_id: None,
                    slot_id: "title".into(),
                    label: "Title".into(),
                    before: "Welcome".into(),
                    after: "Connect your repo".into(),
                }],
                pin_comments: vec![PinComment {
                    x_pct: 72,
                    y_pct: 18,
                    side: None,
                    target: Some("h1[data-copy-slot=\"title\"]: \"Welcome\"".into()),
                    comment: "Make this tighter and align left".into(),
                }],
                ..empty_item("split-ui")
            }],
        })
        .send()
        .await
        .unwrap();
    assert!(submit2.status().is_success());

    let step2_res = tokio::time::timeout(Duration::from_secs(3), step2_fut)
        .await
        .unwrap()
        .unwrap();
    let step2_out: PresentBatchOutput = extract_tool_json(&step2_res);
    assert_eq!(step2_out.batch_index, 2);
    assert_eq!(step2_out.action, Some(NextAction::Finish));
    let step2_fb = step2_out.feedback.unwrap();
    assert_eq!(step2_fb.items[0].copy_edits[0].after, "Connect your repo");
    assert_eq!(step2_fb.items[0].pin_comments.len(), 1);
    assert_eq!(step2_fb.items[0].pin_comments[0].x_pct, 72);
    assert_eq!(
        step2_fb.items[0].pin_comments[0].comment,
        "Make this tighter and align left"
    );

    // get_session returns full history and finished status
    let sess_res = mcp_client
        .call_tool(
            CallToolRequestParams::new("get_session").with_arguments(
                json!({ "session_id": session_id })
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    let sess_out: GetSessionOutput = extract_tool_json(&sess_res);
    assert_eq!(sess_out.status, SessionStatus::Finished);
    assert_eq!(sess_out.latest_batch_index, 2);
    assert_eq!(sess_out.feedbacks.len(), 2);

    let _ = mcp_client.cancel().await;
    harness.shutdown.cancel();
}

#[tokio::test]
async fn timeout_fallback_recovers_via_get_session_and_shutdown_cancels_waiters() {
    let harness = spawn_harness().await;
    let http = reqwest::Client::new();

    let transport = StreamableHttpClientTransport::from_uri(format!("{}/mcp", harness.base_url));
    let mcp_client = ClientConfig::default().serve(transport).await.unwrap();

    let timeout_res = mcp_client
        .call_tool(
            CallToolRequestParams::new("present_batch").with_arguments(
                json!({
                    "title": "Timeout Recovery",
                    "goal": "Verify late browser submit is recoverable via get_session",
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

    let timed_out: PresentBatchOutput = extract_tool_json(&timeout_res);
    assert_eq!(timed_out.status, PresentBatchStatus::TimedOut);
    assert!(timed_out.feedback.is_none());

    http.post(format!(
        "{}/api/sessions/{}/batches/1/submit",
        harness.base_url, timed_out.session_id
    ))
    .json(&BatchFeedback {
        session_id: timed_out.session_id.clone(),
        batch_index: 1,
        submitted_at: String::new(),
        action: Some(NextAction::Pivot),
        branch_from: None,
            trend: None,
        overall_note: "Try something else".into(),
        items: vec![ItemFeedback {
            verdict: Some(Verdict::Reject),
            tags: vec![QuickTag::TooGeneric],
            ..empty_item("item-1")
        }],
    })
    .send()
    .await
    .unwrap();

    let recovered_res = mcp_client
        .call_tool(
            CallToolRequestParams::new("get_session").with_arguments(
                json!({ "session_id": timed_out.session_id })
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    let recovered: GetSessionOutput = extract_tool_json(&recovered_res);
    assert_eq!(recovered.status, SessionStatus::Generating);
    assert_eq!(recovered.feedbacks[0].action, Some(NextAction::Pivot));

    let cancel_fut = tokio::spawn({
        let peer = mcp_client.peer().clone();
        async move {
            peer.call_tool(
                CallToolRequestParams::new("present_batch").with_arguments(
                    json!({
                        "title": "Shutdown Session",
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
        let out: PresentBatchOutput = extract_tool_json(&res);
        assert_eq!(out.status, PresentBatchStatus::Cancelled);
    }
}

#[tokio::test]
async fn duplex_stdio_mcp_transport_exposes_session_tools() {
    let harness = spawn_harness().await;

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
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"present_batch"));
    assert!(names.contains(&"get_session"));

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

#[tokio::test]
async fn cant_say_why_and_colder_trend_steer_the_agent() {
    let harness = spawn_harness().await;
    let http = reqwest::Client::new();
    let transport = StreamableHttpClientTransport::from_uri(format!("{}/mcp", harness.base_url));
    let mcp_client = ClientConfig::default().serve(transport).await.unwrap();

    let fut = tokio::spawn({
        let peer = mcp_client.peer().clone();
        async move {
            peer.call_tool(
                CallToolRequestParams::new("present_batch").with_arguments(
                    json!({
                        "title": "Diagnose",
                        "goal": "Find what feels off",
                        "items": [{ "id": "d1", "kind": "ui", "title": "V1", "question": "?", "html": "<div>1</div>" }]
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
    let session_id = wait_for_batch(&http, &harness.base_url, 1).await;
    http.post(format!("{}/api/sessions/{session_id}/batches/1/submit", harness.base_url))
        .json(&BatchFeedback {
            session_id: session_id.clone(),
            batch_index: 1,
            submitted_at: String::new(),
            action: Some(NextAction::Diagnose),
            branch_from: None,
            trend: Some(Trend::Colder),
            overall_note: String::new(),
            items: vec![empty_item("d1")],
        })
        .send()
        .await
        .unwrap();

    let out: PresentBatchOutput = extract_tool_json(&fut.await.unwrap());
    assert_eq!(out.action, Some(NextAction::Diagnose));
    let hint = out.next_step_hint.unwrap();
    assert!(hint.contains("COLDER"), "{hint}");
    assert!(hint.contains("exactly ONE dimension"), "{hint}");

    let _ = mcp_client.cancel().await;
    harness.shutdown.cancel();
}

#[tokio::test]
async fn decision_tree_branching_and_start_over_from_checkpoint() {
    let harness = spawn_harness().await;
    let http = reqwest::Client::new();

    let transport = StreamableHttpClientTransport::from_uri(format!("{}/mcp", harness.base_url));
    let mcp_client = ClientConfig::default().serve(transport).await.unwrap();

    // Step 1 (root)
    let s1 = tokio::spawn({
        let peer = mcp_client.peer().clone();
        async move {
            peer.call_tool(
                CallToolRequestParams::new("present_batch").with_arguments(
                    json!({
                        "title": "Decision Tree Test",
                        "goal": "Explore branches",
                        "items": [{
                            "id": "i1",
                            "kind": "ui",
                            "title": "Root",
                            "question": "Start?",
                            "html": "<div>1</div>"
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
    let session_id = wait_for_batch(&http, &harness.base_url, 1).await;
    http.post(format!("{}/api/sessions/{session_id}/batches/1/submit", harness.base_url))
        .json(&BatchFeedback {
            session_id: session_id.clone(),
            batch_index: 1,
            submitted_at: String::new(),
            action: Some(NextAction::Continue),
            branch_from: None,
            trend: None,
            overall_note: String::new(),
            items: vec![empty_item("i1")],
        })
        .send()
        .await
        .unwrap();
    let s1_out: PresentBatchOutput = extract_tool_json(&s1.await.unwrap());
    assert_eq!(s1_out.active_lineage, vec![1]);

    // Step 2 (child of 1), user dislikes it and branches back to Step 1
    let s2 = tokio::spawn({
        let peer = mcp_client.peer().clone();
        let sid = session_id.clone();
        async move {
            peer.call_tool(
                CallToolRequestParams::new("present_batch").with_arguments(
                    json!({
                        "session_id": sid,
                        "items": [{
                            "id": "i2",
                            "kind": "ui",
                            "title": "Branch A",
                            "question": "Like A?",
                            "html": "<div>2</div>"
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
    wait_for_batch(&http, &harness.base_url, 2).await;
    let br_res = http
        .post(format!("{}/api/sessions/{session_id}/branch", harness.base_url))
        .json(&json!({ "branch_from": 1, "note": "Try a terminal layout from Step 1" }))
        .send()
        .await
        .unwrap();
    assert!(br_res.status().is_success());

    let s2_out: PresentBatchOutput = extract_tool_json(&s2.await.unwrap());
    assert_eq!(s2_out.action, Some(NextAction::Branch));
    assert_eq!(s2_out.branch_from, Some(1));
    assert_eq!(s2_out.active_lineage, vec![1]);

    // Step 3 (automatically inherits parent_index = 1 from the branch action!)
    let s3 = tokio::spawn({
        let peer = mcp_client.peer().clone();
        let sid = session_id.clone();
        async move {
            peer.call_tool(
                CallToolRequestParams::new("present_batch").with_arguments(
                    json!({
                        "session_id": sid,
                        "items": [{
                            "id": "i3",
                            "kind": "ui",
                            "title": "Branch B (Terminal)",
                            "question": "Like B?",
                            "html": "<div>3</div>"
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
    wait_for_batch(&http, &harness.base_url, 3).await;
    http.post(format!("{}/api/sessions/{session_id}/batches/3/submit", harness.base_url))
        .json(&BatchFeedback {
            session_id: session_id.clone(),
            batch_index: 3,
            submitted_at: String::new(),
            action: Some(NextAction::Finish),
            branch_from: None,
            trend: None,
            overall_note: "Love branch B".into(),
            items: vec![empty_item("i3")],
        })
        .send()
        .await
        .unwrap();

    let s3_out: PresentBatchOutput = extract_tool_json(&s3.await.unwrap());
    assert_eq!(s3_out.parent_index, Some(1));
    assert_eq!(s3_out.active_lineage, vec![1, 3]);

    let _ = mcp_client.cancel().await;
    harness.shutdown.cancel();
}
