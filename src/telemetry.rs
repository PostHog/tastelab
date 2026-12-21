//! Opt-in usage telemetry settings, shared by every tastelab project on this machine.
//!
//! The browser UI runs on 127.0.0.1 at whatever port is free, so browser storage
//! changes with the port. The anonymous id and the consent answer live here instead.

use std::{fs, path::PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TelemetrySettings {
    pub anon_id: String,
    /// None until the person answers the consent banner.
    #[serde(default)]
    pub consent: Option<bool>,
}

fn settings_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("tastelab").join("telemetry.json"))
}

/// DO_NOT_TRACK=1 or TASTELAB_TELEMETRY=0 turns telemetry off without asking.
pub fn disabled_by_env() -> bool {
    let off = |k: &str, vals: &[&str]| std::env::var(k).is_ok_and(|v| vals.contains(&v.trim().to_ascii_lowercase().as_str()));
    off("DO_NOT_TRACK", &["1", "true"]) || off("TASTELAB_TELEMETRY", &["0", "false", "off"])
}

pub fn load() -> TelemetrySettings {
    let existing = settings_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str::<TelemetrySettings>(&raw).ok());
    match existing {
        Some(s) => s,
        None => {
            let fresh = TelemetrySettings { anon_id: uuid::Uuid::new_v4().to_string(), consent: None };
            let _ = save(&fresh);
            fresh
        }
    }
}

pub fn save(settings: &TelemetrySettings) -> Result<(), String> {
    let path = settings_path().ok_or("no config directory on this machine")?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    }
    let raw = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(&path, raw).map_err(|e| format!("failed to write {}: {e}", path.display()))
}
