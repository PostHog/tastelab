use std::fs;

use tempfile::TempDir;

use tastelab::{
    config::ProjectConfig,
    storage::{Storage, validate_localhost_url, validate_round_items},
    theme::wrap_sketch_html,
    types::{
        CopyEditDiff, FeedbackStatus, ItemFeedback, PairInput, QuestionOption, QuestionResponse,
        QuestionResponseKind, QuickTag, Round, RoundDirection, RoundFeedback, RoundItemInput,
        SketchKind, SpectrumInput, Verdict,
    },
};

#[test]
fn feedback_persistence_and_copy_edit_diff_roundtrip() {
    let user_dir = TempDir::new().unwrap();
    let project_dir = TempDir::new().unwrap();
    let storage = Storage::with_user_config_dir(user_dir.path());

    let round = Round {
        id: "round-abc123".into(),
        title: "Empty State Exploration".into(),
        goal: "Calibrate card density and headline copy".into(),
        created_at: "2026-12-08T10:00:00Z".into(),
        items: vec![
            RoundItemInput {
                id: "hero-card".into(),
                kind: SketchKind::Ui,
                category: Some("Layout".into()),
                title: "Compact Technical Card".into(),
                question: "Does this density feel right?".into(),
                html: Some("<h2 data-copy-slot=\"headline\">Start building</h2>".into()),
                pair: None,
                copy_variants: None,
                url: None,
                response: None,
            },
            RoundItemInput {
                id: "ab-motion".into(),
                kind: SketchKind::Pair,
                category: Some("Motion".into()),
                title: "Spring vs Ease-Out".into(),
                question: "Which drawer entrance feels calmer?".into(),
                html: None,
                pair: Some(PairInput {
                    left_label: "Spring".into(),
                    left_html: "<div>A</div>".into(),
                    right_label: "Ease-out".into(),
                    right_html: "<div>B</div>".into(),
                }),
                copy_variants: None,
                url: None,
                response: None,
            },
        ],
    };

    storage.save_round(project_dir.path(), &round).unwrap();
    assert_eq!(
        storage
            .load_sketch_html(project_dir.path(), "round-abc123", "hero-card", None)
            .unwrap()
            .as_deref(),
        Some("<h2 data-copy-slot=\"headline\">Start building</h2>")
    );
    assert_eq!(
        storage
            .load_sketch_html(project_dir.path(), "round-abc123", "ab-motion", Some("right"))
            .unwrap()
            .as_deref(),
        Some("<div>B</div>")
    );

    let draft = RoundFeedback {
        round_id: "round-abc123".into(),
        submitted_at: String::new(),
        direction: Some(RoundDirection::OnTrack),
        overall_note: "Direction 1 wins with sharper headline".into(),
        items: vec![ItemFeedback {
            item_id: "hero-card".into(),
            verdict: Some(Verdict::Accept),
            preferred_variant: None,
            tags: vec![QuickTag::TooWordy, QuickTag::AiSlop],
            note: "Tighten CTA".into(),
            copy_edits: vec![
                CopyEditDiff {
                    variant_id: None,
                    slot_id: "headline".into(),
                    label: "Headline".into(),
                    before: "Start building".into(),
                    after: "Connect repository".into(),
                },
                CopyEditDiff {
                    variant_id: Some("variant-a".into()),
                    slot_id: "cta".into(),
                    label: "Primary CTA".into(),
                    before: "Get started for free".into(),
                    after: "Run tastelab".into(),
                },
            ],
            selected_options: vec![],
            spectrum_value: None,
            answer: String::new(),
            sketch_image_path: None,
            sketch_data_url: None,
        }],
    };

    let state_file = storage
        .save_draft_feedback(project_dir.path(), draft.clone())
        .unwrap();
    assert!(state_file.starts_with(user_dir.path().join("state")));
    assert!(state_file.exists());

    let (status, loaded_draft) = storage
        .load_feedback(project_dir.path(), "round-abc123")
        .unwrap()
        .unwrap();
    assert_eq!(status, FeedbackStatus::Pending);
    assert_eq!(loaded_draft.items[0].copy_edits, draft.items[0].copy_edits);
    assert_eq!(
        loaded_draft.items[0].tags,
        vec![QuickTag::TooWordy, QuickTag::AiSlop]
    );

    let submitted = storage.submit_feedback(project_dir.path(), draft).unwrap();
    assert!(!submitted.submitted_at.is_empty());

    let (status_after, loaded_submitted) = storage
        .load_feedback(project_dir.path(), "round-abc123")
        .unwrap()
        .unwrap();
    assert_eq!(status_after, FeedbackStatus::Submitted);
    assert_eq!(loaded_submitted, submitted);
}

#[test]
fn rejects_css_files_path_traversal_and_injects_valid_tokens() {
    let outer = TempDir::new().unwrap();
    let secret_css = outer.path().join("secret.css");
    fs::write(&secret_css, "body { color: red; }").unwrap();

    let project_dir = outer.path().join("repo");
    fs::create_dir_all(project_dir.join(".tastelab")).unwrap();

    // Parent-dir traversal must be rejected
    fs::write(
        project_dir.join(".tastelab").join("tastelab.toml"),
        r#"css_files = ["../secret.css"]"#,
    )
    .unwrap();
    let err = ProjectConfig::load(&project_dir).unwrap_err();
    assert!(err.contains("path traversal rejected"), "got: {err}");

    // Symlink escaping project_dir must also be rejected
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&secret_css, project_dir.join("linked.css")).unwrap();
        fs::write(
            project_dir.join(".tastelab").join("tastelab.toml"),
            r#"css_files = ["./linked.css"]"#,
        )
        .unwrap();
        let sym_err = ProjectConfig::load(&project_dir).unwrap_err();
        assert!(sym_err.contains("path traversal rejected"), "got: {sym_err}");
    }

    // Valid in-repo CSS file + token overrides succeed
    fs::create_dir_all(project_dir.join("styles")).unwrap();
    fs::write(
        project_dir.join("styles").join("tokens.css"),
        ".brand-chip { border-radius: 999px; }",
    )
    .unwrap();
    fs::write(
        project_dir.join(".tastelab").join("tastelab.toml"),
        r##"
css_files = ["./styles/tokens.css"]

[tokens.light]
primary = "#f54e00"
"##,
    )
    .unwrap();

    let wrapped = wrap_sketch_html(
        &project_dir,
        "item-1",
        None,
        "light",
        "<button data-copy-slot=\"cta\">Deploy</button>",
    )
    .unwrap();

    assert!(wrapped.contains("--primary: #f54e00;"));
    assert!(wrapped.contains(".brand-chip { border-radius: 999px; }"));
    assert!(wrapped.contains("tastelab:copy_edit"));
}

#[test]
fn validates_localhost_urls_strictly() {
    assert!(validate_localhost_url("http://localhost:3000").is_ok());
    assert!(validate_localhost_url("http://localhost:5173/preview?tab=1").is_ok());
    assert!(validate_localhost_url("http://127.0.0.1:8080/app").is_ok());

    assert!(validate_localhost_url("https://example.com:3000").is_err());
    assert!(validate_localhost_url("http://localhost.evil.com:3000").is_err());
    assert!(validate_localhost_url("http://127.0.0.1@evil.com:3000").is_err());
    assert!(validate_localhost_url("http://0.0.0.0:3000").is_err());
    assert!(validate_localhost_url("http://localhost").is_err());
}

#[test]
fn validates_question_items() {
    let base = |response: Option<QuestionResponse>| RoundItemInput {
        id: "q1".into(),
        kind: SketchKind::Question,
        category: Some("Framing".into()),
        title: "References".into(),
        question: "What onboarding did you like?".into(),
        html: None,
        pair: None,
        copy_variants: None,
        url: None,
        response,
    };

    assert!(validate_round_items(&[base(None)]).is_err());
    assert!(
        validate_round_items(&[base(Some(QuestionResponse {
            kind: QuestionResponseKind::SingleSelect,
            context: None,
            placeholder: None,
            options: vec![],
            spectrum: None,
        }))])
        .is_err()
    );
    assert!(
        validate_round_items(&[base(Some(QuestionResponse {
            kind: QuestionResponseKind::Spectrum,
            context: None,
            placeholder: None,
            options: vec![],
            spectrum: None,
        }))])
        .is_err()
    );

    assert!(
        validate_round_items(&[
            base(Some(QuestionResponse {
                kind: QuestionResponseKind::Text,
                context: Some("Paste URLs".into()),
                placeholder: Some("e.g. Linear".into()),
                options: vec![],
                spectrum: None,
            })),
            RoundItemInput {
                id: "q2".into(),
                ..base(Some(QuestionResponse {
                    kind: QuestionResponseKind::SingleSelect,
                    context: None,
                    placeholder: None,
                    options: vec![QuestionOption {
                        id: "sandbox".into(),
                        label: "Live sandbox".into(),
                        description: None,
                    }],
                    spectrum: None,
                }))
            },
            RoundItemInput {
                id: "q3".into(),
                ..base(Some(QuestionResponse {
                    kind: QuestionResponseKind::Spectrum,
                    context: None,
                    placeholder: None,
                    options: vec![],
                    spectrum: Some(SpectrumInput {
                        left_label: "Dense".into(),
                        right_label: "Airy".into(),
                    }),
                }))
            },
        ])
        .is_ok()
    );
}
