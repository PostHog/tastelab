//! Update check and `tastelab update`.
//!
//! Both shell out to `curl`, which install.sh already requires, so the binary
//! carries no HTTP client. The check asks GitHub where /releases/latest
//! redirects (no API, so no rate limit) at most once a day, and never when the
//! user opted out of outbound requests.

use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const REPO: &str = "PostHog/tastelab";
const CHECK_EVERY_SECS: u64 = 24 * 60 * 60;
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Serialize, Deserialize, Default)]
struct Cache {
    checked_at: u64,
    latest: Option<String>,
}

fn cache_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("tastelab").join("update.json"))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `DO_NOT_TRACK=1` and `TASTELAB_TELEMETRY=0` also turn the check off.
fn disabled() -> bool {
    crate::telemetry::disabled_by_env() || std::env::var("TASTELAB_NO_UPDATE_CHECK").is_ok_and(|v| v == "1")
}

/// "v0.3.1" or "0.3.1" -> (0, 3, 1). None for anything else.
fn parse(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v.trim().trim_start_matches('v').splitn(3, '.');
    let n = |s: Option<&str>| s?.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok();
    Some((n(it.next())?, n(it.next())?, n(it.next())?))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    matches!((parse(latest), parse(current)), (Some(l), Some(c)) if l > c)
}

fn fetch_latest_tag() -> Option<String> {
    let out = Command::new("curl")
        .args([
            "-fsSLI",
            "--max-time",
            "5",
            "-o",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "-w",
            "%{url_effective}",
            &format!("https://github.com/{REPO}/releases/latest"),
        ])
        .output()
        .ok()?;
    let url = String::from_utf8(out.stdout).ok()?;
    let tag = url.rsplit("/tag/").next()?.trim().to_string();
    parse(&tag).map(|_| tag)
}

/// The newer release tag, if there is one. Uses the cache when it is fresh.
/// Blocking: call from a background thread.
pub fn newer_release() -> Option<String> {
    if disabled() {
        return None;
    }
    let path = cache_path();
    let cached: Option<Cache> = path
        .as_ref()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok());
    let latest = match cached {
        Some(c) if now().saturating_sub(c.checked_at) < CHECK_EVERY_SECS => c.latest,
        _ => {
            let latest = fetch_latest_tag();
            if let Some(p) = &path {
                let _ = std::fs::create_dir_all(p.parent().unwrap_or(p));
                let cache = Cache { checked_at: now(), latest: latest.clone() };
                let _ = std::fs::write(p, serde_json::to_vec(&cache).unwrap_or_default());
            }
            latest
        }
    };
    latest.filter(|l| is_newer(l, CURRENT))
}

pub const UPDATE_HINT: &str = "run `tastelab update`";

/// Re-runs install.sh into the directory of the running binary. install.sh
/// verifies the SHA-256 and replaces the file with `mv`, which is safe while
/// another tastelab process is running from it.
pub fn run_update() -> Result<(), String> {
    if cfg!(windows) {
        return Err(format!(
            "self-update is not supported on Windows yet. Download the latest zip from https://github.com/{REPO}/releases/latest"
        ));
    }
    let exe = std::env::current_exe().map_err(|e| format!("cannot find the tastelab binary: {e}"))?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let dir = exe.parent().ok_or("cannot find the install directory")?;
    if exe.file_name().and_then(|n| n.to_str()) != Some("tastelab") {
        return Err(format!(
            "{} was not installed by install.sh; update it the way you installed it",
            exe.display()
        ));
    }
    match fetch_latest_tag() {
        Some(tag) if !is_newer(&tag, CURRENT) => {
            eprintln!("[tastelab] already up to date ({CURRENT})");
            return Ok(());
        }
        None => return Err("could not reach GitHub to find the latest release".into()),
        Some(_) => {}
    }
    let script = format!("curl -fsSL https://raw.githubusercontent.com/{REPO}/main/install.sh | sh");
    let status = Command::new("sh")
        .arg("-c")
        .arg(&script)
        .env("TASTELAB_INSTALL_DIR", dir)
        .status()
        .map_err(|e| format!("failed to run the installer: {e}"))?;
    if !status.success() {
        return Err("the installer failed; nothing was changed".into());
    }
    let new = Command::new(&exe).arg("--version").output().ok();
    let v = new.map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_start_matches("tastelab ").to_string());
    eprintln!("[tastelab] updated: {} -> {}", CURRENT, v.unwrap_or_default());
    eprintln!("[tastelab] restart your agent so it starts the new version");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::is_newer;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v0.3.0", "0.2.0"));
        assert!(is_newer("v0.2.10", "0.2.9"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("v0.2.0", "0.2.0"));
        assert!(!is_newer("v0.1.9", "0.2.0"));
        assert!(!is_newer("garbage", "0.2.0"));
    }
}
