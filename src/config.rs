use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub const DEFAULT_PORT: u16 = 4179;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ThemeTokens {
    #[serde(default)]
    pub light: BTreeMap<String, String>,
    #[serde(default)]
    pub dark: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ProjectConfig {
    pub port: Option<u16>,
    #[serde(default)]
    pub css_files: Vec<String>,
    #[serde(default)]
    pub font_urls: Vec<String>,
    #[serde(default)]
    pub tokens: ThemeTokens,
}

impl ProjectConfig {
    pub fn load(project_dir: &Path) -> Result<Self, String> {
        let path = project_dir.join(".tastelab").join("tastelab.toml");
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        let cfg: Self =
            toml::from_str(&raw).map_err(|e| format!("invalid {}: {e}", path.display()))?;
        cfg.resolve_css_files(project_dir)?;
        Ok(cfg)
    }

    pub fn resolve_css_files(&self, project_dir: &Path) -> Result<Vec<PathBuf>, String> {
        if self.css_files.is_empty() {
            return Ok(Vec::new());
        }
        let canonical_root = fs::canonicalize(project_dir)
            .map_err(|e| format!("failed to canonicalize project root {}: {e}", project_dir.display()))?;

        let mut resolved = Vec::with_capacity(self.css_files.len());
        for entry in &self.css_files {
            let candidate_rel = Path::new(entry);
            if candidate_rel.is_absolute()
                || candidate_rel
                    .components()
                    .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
            {
                return Err(format!(
                    "css_files entry '{entry}' escapes project root (path traversal rejected)"
                ));
            }
            let joined = canonical_root.join(candidate_rel);
            let canonical_file = fs::canonicalize(&joined)
                .map_err(|e| format!("css_files entry '{entry}' cannot be resolved: {e}"))?;
            if !canonical_file.starts_with(&canonical_root) {
                return Err(format!(
                    "css_files entry '{entry}' resolves outside project root (path traversal rejected)"
                ));
            }
            resolved.push(canonical_file);
        }
        Ok(resolved)
    }
}
