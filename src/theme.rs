use std::{collections::BTreeMap, fs, path::Path};

use crate::config::ProjectConfig;

fn default_light_tokens() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("background".into(), "#ffffff".into()),
        ("foreground".into(), "#111827".into()),
        ("card".into(), "#ffffff".into()),
        ("muted".into(), "#f3f4f6".into()),
        ("muted-foreground".into(), "#6b7280".into()),
        ("border".into(), "#e5e7eb".into()),
        ("primary".into(), "#111827".into()),
        ("primary-foreground".into(), "#ffffff".into()),
        (
            "font-sans".into(),
            "Inter, system-ui, -apple-system, BlinkMacSystemFont, sans-serif".into(),
        ),
        ("radius".into(), "0.5rem".into()),
    ])
}

fn default_dark_tokens() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("background".into(), "#0b0c0e".into()),
        ("foreground".into(), "#f9fafb".into()),
        ("card".into(), "#121316".into()),
        ("muted".into(), "#1f2128".into()),
        ("muted-foreground".into(), "#9ca3af".into()),
        ("border".into(), "#272a34".into()),
        ("primary".into(), "#f9fafb".into()),
        ("primary-foreground".into(), "#0b0c0e".into()),
        (
            "font-sans".into(),
            "Inter, system-ui, -apple-system, BlinkMacSystemFont, sans-serif".into(),
        ),
        ("radius".into(), "0.5rem".into()),
    ])
}

fn sanitize_token_name(name: &str) -> String {
    let trimmed = name.trim().trim_start_matches("--");
    trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

fn sanitize_css_value(val: &str) -> String {
    val.replace([';', '{', '}', '<', '>'], "")
}

fn escape_html_attr(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn build_css_preamble(project_dir: &Path) -> Result<(String, Vec<String>), String> {
    let cfg = ProjectConfig::load(project_dir)?;
    let css_paths = cfg.resolve_css_files(project_dir)?;

    let mut light = default_light_tokens();
    for (k, v) in &cfg.tokens.light {
        light.insert(k.clone(), v.clone());
    }

    let mut dark = default_dark_tokens();
    for (k, v) in &cfg.tokens.light {
        if !cfg.tokens.dark.contains_key(k) && (k == "font-sans" || k == "radius") {
            dark.insert(k.clone(), v.clone());
        }
    }
    for (k, v) in &cfg.tokens.dark {
        dark.insert(k.clone(), v.clone());
    }

    let mut css = String::from(":root {\n");
    for (k, v) in &light {
        let key = sanitize_token_name(k);
        if !key.is_empty() {
            css.push_str(&format!("  --{key}: {};\n", sanitize_css_value(v)));
        }
    }
    css.push_str("}\n[data-theme=\"dark\"] {\n");
    for (k, v) in &dark {
        let key = sanitize_token_name(k);
        if !key.is_empty() {
            css.push_str(&format!("  --{key}: {};\n", sanitize_css_value(v)));
        }
    }
    css.push_str("}\n");

    for path in css_paths {
        let file_css = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        css.push_str(&file_css.replace("</style", "<\\/style"));
        css.push('\n');
    }

    css.push_str(
        r#"*, *::before, *::after { box-sizing: border-box; }
html, body { margin: 0; padding: 0; font-family: var(--font-sans); background: var(--background); color: var(--foreground); }
[data-copy-slot] { transition: outline-color 120ms ease; }
[data-copy-slot]:hover { outline: 1px dashed var(--muted-foreground); outline-offset: 2px; cursor: text; }
[data-copy-slot]:focus { outline: 1px dashed var(--primary); outline-offset: 2px; }
html.tastelab-pin-mode, html.tastelab-pin-mode * { cursor: crosshair !important; }
.tastelab-pin-hover { outline: 2px solid var(--primary) !important; outline-offset: 1px !important; }
"#,
    );

    Ok((css, cfg.font_urls))
}

pub fn wrap_sketch_html(
    project_dir: &Path,
    item_id: &str,
    side: Option<&str>,
    theme: &str,
    raw_html: &str,
) -> Result<String, String> {
    let active_theme = if theme == "dark" { "dark" } else { "light" };
    let (css, font_urls) = build_css_preamble(project_dir)?;

    let mut font_links = String::new();
    for url in font_urls {
        font_links.push_str(&format!(
            "<link rel=\"stylesheet\" href=\"{}\">\n",
            escape_html_attr(&url)
        ));
    }

    let item_json = serde_json::to_string(item_id).unwrap_or_else(|_| "\"\"".into());
    let side_json = serde_json::to_string(&side).unwrap_or_else(|_| "null".into());

    let runtime_script = format!(
        r#"<script>
(() => {{
  const ITEM_ID = {item_json};
  const SIDE = {side_json};
  let pinMode = false;
  let hoveredEl = null;

  const describeTarget = (el) => {{
    if (!el || !el.tagName) return null;
    const tag = el.tagName.toLowerCase();
    const id = el.id ? '#' + el.id : '';
    const slot = el.getAttribute && el.getAttribute('data-copy-slot');
    const txt = (el.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 48);
    let label = tag + id + (slot ? `[data-copy-slot="${{slot}}"]` : '');
    if (txt) label += `: "${{txt}}"`;
    return label;
  }};

  window.addEventListener('message', (e) => {{
    if (!e.data) return;
    if (e.data.type === 'tastelab:theme') {{
      document.documentElement.dataset.theme = e.data.theme === 'dark' ? 'dark' : 'light';
    }} else if (e.data.type === 'tastelab:pin_mode') {{
      pinMode = Boolean(e.data.enabled);
      document.documentElement.classList.toggle('tastelab-pin-mode', pinMode);
      if (!pinMode && hoveredEl) {{
        hoveredEl.classList.remove('tastelab-pin-hover');
        hoveredEl = null;
      }}
    }}
  }});

  document.addEventListener('mouseover', (ev) => {{
    if (!pinMode) return;
    if (hoveredEl) hoveredEl.classList.remove('tastelab-pin-hover');
    hoveredEl = ev.target && ev.target.classList ? ev.target : null;
    if (hoveredEl) hoveredEl.classList.add('tastelab-pin-hover');
  }}, true);

  document.addEventListener('click', (ev) => {{
    if (!pinMode) return;
    ev.preventDefault();
    ev.stopPropagation();
    const w = Math.max(window.innerWidth || 1, 1);
    const h = Math.max(window.innerHeight || 1, 1);
    const xPct = Math.max(0, Math.min(100, Math.round((ev.clientX / w) * 100)));
    const yPct = Math.max(0, Math.min(100, Math.round((ev.clientY / h) * 100)));
    parent.postMessage({{
      type: 'tastelab:pin_click',
      itemId: ITEM_ID,
      side: SIDE,
      x_pct: xPct,
      y_pct: yPct,
      target: describeTarget(ev.target),
    }}, '*');
  }}, true);

  window.addEventListener('DOMContentLoaded', () => {{
    document.querySelectorAll('[data-copy-slot]').forEach((el) => {{
      const slotId = el.getAttribute('data-copy-slot') || '';
      if (!slotId) return;
      const before = (el.textContent || '').trim();
      const label = el.getAttribute('data-copy-label') || slotId;
      el.addEventListener('click', (ev) => {{
        if (pinMode) return;
        ev.stopPropagation();
        el.contentEditable = 'true';
        el.focus();
      }});
      el.addEventListener('keydown', (ev) => {{
        if (ev.key === 'Enter' && !ev.shiftKey) {{ ev.preventDefault(); el.blur(); }}
      }});
      el.addEventListener('blur', () => {{
        const after = (el.textContent || '').trim();
        parent.postMessage({{ type: 'tastelab:copy_edit', itemId: ITEM_ID, slotId, label, before, after }}, '*');
      }});
    }});
  }});
}})();
</script>"#
    );

    Ok(format!(
        "<!doctype html>\n<html lang=\"en\" data-theme=\"{active_theme}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n{font_links}<style>\n{css}</style>\n{runtime_script}\n</head>\n<body>\n{raw_html}\n</body>\n</html>\n"
    ))
}
