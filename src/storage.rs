use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use base64::Engine as _;
use sha2::{Digest, Sha256};

use crate::types::{
    Batch, BatchFeedback, BatchItemInput, NextAction, QuestionResponseKind, Session, SessionStatus,
    SketchKind,
};

#[derive(Clone, Debug)]
pub struct Storage {
    user_config_dir: PathBuf,
}

impl Default for Storage {
    fn default() -> Self {
        Self::new()
    }
}

impl Storage {
    pub fn new() -> Self {
        let user_config_dir = std::env::var_os("TASTELAB_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|h| h.join(".config").join("tastelab")))
            .unwrap_or_else(|| PathBuf::from(".tastelab-user"));
        Self { user_config_dir }
    }

    pub fn with_user_config_dir(user_config_dir: impl Into<PathBuf>) -> Self {
        Self {
            user_config_dir: user_config_dir.into(),
        }
    }

    pub fn user_config_dir(&self) -> &Path {
        &self.user_config_dir
    }

    pub fn project_hash(project_dir: &Path) -> String {
        let canonical = fs::canonicalize(project_dir).unwrap_or_else(|_| project_dir.to_path_buf());
        let mut hasher = Sha256::new();
        hasher.update(canonical.to_string_lossy().as_bytes());
        let digest = hasher.finalize();
        digest[..8].iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn session_dir(&self, project_dir: &Path, session_id: &str) -> Result<PathBuf, String> {
        validate_safe_id(session_id)?;
        Ok(project_dir.join(".tastelab").join("sessions").join(session_id))
    }

    pub fn feedback_path(
        &self,
        project_dir: &Path,
        session_id: &str,
        batch_index: usize,
    ) -> Result<PathBuf, String> {
        validate_safe_id(session_id)?;
        let hash = Self::project_hash(project_dir);
        Ok(self
            .user_config_dir
            .join("state")
            .join(hash)
            .join(format!("{session_id}.batch-{batch_index}.feedback.json")))
    }

    pub fn drawing_path(
        &self,
        project_dir: &Path,
        session_id: &str,
        batch_index: usize,
        item_id: &str,
    ) -> Result<PathBuf, String> {
        validate_safe_id(session_id)?;
        validate_safe_id(item_id)?;
        let hash = Self::project_hash(project_dir);
        Ok(self
            .user_config_dir
            .join("state")
            .join(hash)
            .join(format!("{session_id}.batch-{batch_index}.{item_id}.png")))
    }

    pub fn load_drawing(
        &self,
        project_dir: &Path,
        session_id: &str,
        batch_index: usize,
        item_id: &str,
    ) -> Result<Option<Vec<u8>>, String> {
        let path = self.drawing_path(project_dir, session_id, batch_index, item_id)?;
        if !path.exists() {
            return Ok(None);
        }
        fs::read(&path)
            .map(Some)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))
    }

    pub fn save_session_batch(
        &self,
        project_dir: &Path,
        session: &Session,
        batch: &Batch,
    ) -> Result<PathBuf, String> {
        validate_batch_items(&batch.items)?;
        let dir = self.session_dir(project_dir, &session.id)?;
        let sketches_dir = dir
            .join("batches")
            .join(batch.index.to_string())
            .join("sketches");
        fs::create_dir_all(&sketches_dir)
            .map_err(|e| format!("failed to create {}: {e}", sketches_dir.display()))?;

        for item in &batch.items {
            match item.kind {
                SketchKind::Ui | SketchKind::Animation => {
                    let html = item.html.as_deref().unwrap_or_default();
                    let path = sketches_dir.join(format!("{}.html", item.id));
                    fs::write(&path, html)
                        .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
                }
                SketchKind::Pair => {
                    if let Some(pair) = &item.pair {
                        let left_path = sketches_dir.join(format!("{}-left.html", item.id));
                        let right_path = sketches_dir.join(format!("{}-right.html", item.id));
                        fs::write(&left_path, &pair.left_html)
                            .map_err(|e| format!("failed to write {}: {e}", left_path.display()))?;
                        fs::write(&right_path, &pair.right_html).map_err(|e| {
                            format!("failed to write {}: {e}", right_path.display())
                        })?;
                    }
                }
                SketchKind::Copy | SketchKind::Url | SketchKind::Question => {}
            }
        }

        let session_json_path = dir.join("session.json");
        let serialized = serde_json::to_string_pretty(session)
            .map_err(|e| format!("failed to serialize session: {e}"))?;
        fs::write(&session_json_path, serialized)
            .map_err(|e| format!("failed to write {}: {e}", session_json_path.display()))?;

        ensure_tastelab_gitignore(project_dir);
        Ok(dir)
    }

    pub fn load_session(
        &self,
        project_dir: &Path,
        session_id: &str,
    ) -> Result<Option<Session>, String> {
        let path = self.session_dir(project_dir, session_id)?.join("session.json");
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        let session: Session = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid {}: {e}", path.display()))?;
        Ok(Some(session))
    }

    pub fn load_latest_session(&self, project_dir: &Path) -> Result<Option<Session>, String> {
        let root = project_dir.join(".tastelab").join("sessions");
        if !root.exists() {
            return Ok(None);
        }
        let entries = fs::read_dir(&root)
            .map_err(|e| format!("failed to read {}: {e}", root.display()))?;
        let mut latest: Option<Session> = None;
        for entry in entries.flatten() {
            let session_json = entry.path().join("session.json");
            if !session_json.is_file() {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&session_json)
                && let Ok(session) = serde_json::from_str::<Session>(&raw)
                && latest
                    .as_ref()
                    .is_none_or(|cur| session_last_timestamp(&session) >= session_last_timestamp(cur))
            {
                latest = Some(session);
            }
        }
        Ok(latest)
    }

    pub fn load_sketch_html(
        &self,
        project_dir: &Path,
        session_id: &str,
        batch_index: usize,
        item_id: &str,
        side: Option<&str>,
    ) -> Result<Option<String>, String> {
        validate_safe_id(session_id)?;
        validate_safe_id(item_id)?;
        let filename = match side {
            Some("left") => format!("{item_id}-left.html"),
            Some("right") => format!("{item_id}-right.html"),
            Some(other) => return Err(format!("invalid sketch side '{other}'")),
            None => format!("{item_id}.html"),
        };
        let path = self
            .session_dir(project_dir, session_id)?
            .join("batches")
            .join(batch_index.to_string())
            .join("sketches")
            .join(filename);
        if !path.exists() {
            return Ok(None);
        }
        let html = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        Ok(Some(html))
    }

    pub fn save_draft_feedback(
        &self,
        project_dir: &Path,
        mut feedback: BatchFeedback,
    ) -> Result<PathBuf, String> {
        if let Some(existing) =
            self.load_batch_feedback(project_dir, &feedback.session_id, feedback.batch_index)?
            && !existing.submitted_at.trim().is_empty()
        {
            return self.feedback_path(project_dir, &feedback.session_id, feedback.batch_index);
        }
        feedback.submitted_at.clear();
        self.persist_item_drawings(project_dir, &mut feedback)?;
        self.write_feedback_file(project_dir, &feedback)
    }

    pub fn submit_feedback(
        &self,
        project_dir: &Path,
        mut feedback: BatchFeedback,
    ) -> Result<BatchFeedback, String> {
        if feedback.submitted_at.trim().is_empty() {
            feedback.submitted_at = now_iso8601_utc();
        }
        if feedback.action.is_none() {
            feedback.action = Some(NextAction::Continue);
        }
        self.persist_item_drawings(project_dir, &mut feedback)?;
        self.write_feedback_file(project_dir, &feedback)?;
        Ok(feedback)
    }

    fn persist_item_drawings(
        &self,
        project_dir: &Path,
        feedback: &mut BatchFeedback,
    ) -> Result<(), String> {
        const MAX_PNG_BYTES: usize = 5 * 1024 * 1024;
        const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

        for item in &mut feedback.items {
            let Some(data_url) = item.sketch_data_url.take() else {
                continue;
            };
            let trimmed = data_url.trim();
            if trimmed.is_empty() {
                let path = self.drawing_path(
                    project_dir,
                    &feedback.session_id,
                    feedback.batch_index,
                    &item.item_id,
                )?;
                if path.exists() {
                    let _ = fs::remove_file(&path);
                }
                item.sketch_image_path = None;
                continue;
            }
            let b64 = trimmed
                .strip_prefix("data:image/png;base64,")
                .ok_or_else(|| {
                    format!(
                        "item '{}' sketch_data_url must start with 'data:image/png;base64,'",
                        item.item_id
                    )
                })?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .map_err(|e| format!("item '{}' invalid base64 PNG: {e}", item.item_id))?;
            if bytes.len() > MAX_PNG_BYTES {
                return Err(format!(
                    "item '{}' sketch PNG exceeds 5 MiB limit",
                    item.item_id
                ));
            }
            if bytes.len() < PNG_MAGIC.len() || &bytes[..8] != PNG_MAGIC {
                return Err(format!("item '{}' sketch data is not a valid PNG", item.item_id));
            }
            let path = self.drawing_path(
                project_dir,
                &feedback.session_id,
                feedback.batch_index,
                &item.item_id,
            )?;
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
            }
            fs::write(&path, &bytes)
                .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
            item.sketch_image_path = Some(path.to_string_lossy().into_owned());
        }
        Ok(())
    }

    fn write_feedback_file(
        &self,
        project_dir: &Path,
        feedback: &BatchFeedback,
    ) -> Result<PathBuf, String> {
        let path = self.feedback_path(project_dir, &feedback.session_id, feedback.batch_index)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
        }
        let serialized = serde_json::to_string_pretty(feedback)
            .map_err(|e| format!("failed to serialize feedback: {e}"))?;
        fs::write(&path, serialized)
            .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
        Ok(path)
    }

    pub fn load_batch_feedback(
        &self,
        project_dir: &Path,
        session_id: &str,
        batch_index: usize,
    ) -> Result<Option<BatchFeedback>, String> {
        let path = self.feedback_path(project_dir, session_id, batch_index)?;
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        let fb: BatchFeedback = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid {}: {e}", path.display()))?;
        Ok(Some(fb))
    }

    pub fn load_all_feedback(
        &self,
        project_dir: &Path,
        session: &Session,
    ) -> Result<Vec<BatchFeedback>, String> {
        let mut out = Vec::new();
        for batch in &session.batches {
            if let Some(fb) = self.load_batch_feedback(project_dir, &session.id, batch.index)? {
                out.push(fb);
            }
        }
        Ok(out)
    }

    pub fn derive_session_status(
        &self,
        project_dir: &Path,
        session: &Session,
    ) -> Result<SessionStatus, String> {
        let Some(latest) = session.batches.last() else {
            return Ok(SessionStatus::Generating);
        };
        let Some(fb) = self.load_batch_feedback(project_dir, &session.id, latest.index)? else {
            return Ok(SessionStatus::Pending);
        };
        if fb.submitted_at.trim().is_empty() {
            return Ok(SessionStatus::Pending);
        }
        match fb.action {
            Some(NextAction::Finish) => Ok(SessionStatus::Finished),
            _ => Ok(SessionStatus::Generating),
        }
    }

    pub fn init_project(&self, project_dir: &Path) -> Result<PathBuf, String> {
        let dir = project_dir.join(".tastelab");
        fs::create_dir_all(&dir)
            .map_err(|e| format!("failed to create {}: {e}", dir.display()))?;

        let toml_path = dir.join("tastelab.toml");
        if !toml_path.exists() {
            fs::write(&toml_path, STARTER_TOML)
                .map_err(|e| format!("failed to write {}: {e}", toml_path.display()))?;
        }

        ensure_tastelab_gitignore(project_dir);
        Ok(toml_path)
    }
}

fn session_last_timestamp(session: &Session) -> &str {
    session
        .batches
        .last()
        .map(|b| b.created_at.as_str())
        .unwrap_or(session.created_at.as_str())
}

pub fn session_lineage(session: &Session, batch_index: usize) -> Vec<usize> {
    let mut path = Vec::new();
    let mut cur = Some(batch_index);
    let mut guard = 0;
    while let Some(idx) = cur {
        if guard > session.batches.len() {
            break;
        }
        guard += 1;
        let Some(batch) = session.batches.iter().find(|b| b.index == idx) else {
            break;
        };
        path.push(batch.index);
        cur = batch.parent_index;
    }
    path.reverse();
    path
}

fn ensure_tastelab_gitignore(project_dir: &Path) {
    let gitignore = project_dir.join(".tastelab").join(".gitignore");
    if !gitignore.exists() {
        let _ = fs::write(&gitignore, "sessions/\nrounds/\n");
    }
}

pub fn validate_safe_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 128 || id == "." || id == ".." {
        return Err(format!("invalid identifier '{id}'"));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(format!(
            "identifier '{id}' may only contain ASCII letters, digits, '-', '_', or '.'"
        ));
    }
    Ok(())
}

pub fn validate_localhost_url(raw: &str) -> Result<(), String> {
    let rest = raw
        .strip_prefix("http://localhost")
        .or_else(|| raw.strip_prefix("http://127.0.0.1"))
        .ok_or_else(|| {
            format!(
                "url '{raw}' rejected: only http://localhost:* or http://127.0.0.1:* are allowed"
            )
        })?;

    let after_colon = rest.strip_prefix(':').ok_or_else(|| {
        format!(
            "url '{raw}' rejected: explicit port required (http://localhost:* or http://127.0.0.1:*)"
        )
    })?;

    let port_end = after_colon
        .find(['/', '?', '#'])
        .unwrap_or(after_colon.len());
    let port_str = &after_colon[..port_end];
    let port: u16 = port_str
        .parse()
        .map_err(|_| format!("url '{raw}' rejected: invalid port"))?;
    if port == 0 {
        return Err(format!("url '{raw}' rejected: port cannot be 0"));
    }
    Ok(())
}

pub fn validate_batch_items(items: &[BatchItemInput]) -> Result<(), String> {
    if items.is_empty() || items.len() > 12 {
        return Err(format!(
            "batch must contain between 1 and 12 items (got {})",
            items.len()
        ));
    }
    let mut ids = std::collections::HashSet::with_capacity(items.len());
    for item in items {
        validate_safe_id(&item.id)?;
        if !ids.insert(item.id.as_str()) {
            return Err(format!("duplicate item id '{}'", item.id));
        }
        match item.kind {
            SketchKind::Ui | SketchKind::Animation => {
                if item.html.as_deref().unwrap_or_default().trim().is_empty() {
                    return Err(format!(
                        "item '{}' (ui/animation) requires non-empty 'html'",
                        item.id
                    ));
                }
            }
            SketchKind::Pair => {
                if item.pair.is_none() {
                    return Err(format!("item '{}' (pair) requires 'pair'", item.id));
                }
            }
            SketchKind::Copy => {
                let variants = item.copy_variants.as_deref().unwrap_or_default();
                if variants.is_empty() {
                    return Err(format!(
                        "item '{}' (copy) requires non-empty 'copy_variants'",
                        item.id
                    ));
                }
            }
            SketchKind::Url => {
                let url = item
                    .url
                    .as_deref()
                    .ok_or_else(|| format!("item '{}' (url) requires 'url'", item.id))?;
                validate_localhost_url(url)?;
            }
            SketchKind::Question => {
                let resp = item
                    .response
                    .as_ref()
                    .ok_or_else(|| format!("item '{}' (question) requires 'response'", item.id))?;
                match resp.kind {
                    QuestionResponseKind::Text | QuestionResponseKind::Sketch => {}
                    QuestionResponseKind::SingleSelect | QuestionResponseKind::MultiSelect => {
                        if resp.options.is_empty() {
                            return Err(format!(
                                "item '{}' (question/{:?}) requires non-empty 'response.options'",
                                item.id, resp.kind
                            ));
                        }
                    }
                    QuestionResponseKind::Spectrum => {
                        let spec = resp.spectrum.as_ref().ok_or_else(|| {
                            format!(
                                "item '{}' (question/spectrum) requires 'response.spectrum'",
                                item.id
                            )
                        })?;
                        if spec.left_label.trim().is_empty() || spec.right_label.trim().is_empty() {
                            return Err(format!(
                                "item '{}' (question/spectrum) requires non-empty left_label and right_label",
                                item.id
                            ));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn now_iso8601_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;

    // Howard Hinnant's civil-from-days algorithm (http://howardhinnant.github.io/date_algorithms.html)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

const STARTER_TOML: &str = r##"# TasteLab project configuration (optional)
port = 4179

# Local CSS files inside this repository (e.g. ["./src/styles/tokens.css"])
css_files = []

# Optional font stylesheets
font_urls = []

[tokens.light]
background = "#ffffff"
foreground = "#111827"
card = "#ffffff"
muted = "#f3f4f6"
muted-foreground = "#6b7280"
border = "#e5e7eb"
primary = "#111827"
primary-foreground = "#ffffff"
font-sans = "Inter, system-ui, -apple-system, sans-serif"
radius = "0.5rem"

[tokens.dark]
background = "#0b0c0e"
foreground = "#f9fafb"
card = "#121316"
muted = "#1f2128"
muted-foreground = "#9ca3af"
border = "#272a34"
primary = "#f9fafb"
primary-foreground = "#0b0c0e"
"##;
