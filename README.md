# TasteLab

TasteLab is a local web interface and MCP server for UI, motion, and copy calibration.

A coding agent sends HTML sketches, copy variants, or calibration questions to TasteLab. You review each item in your browser, edit copy inline, or draw on a canvas. TasteLab returns your structured feedback to the agent before the agent writes production code.

## Install

### macOS and Linux

Run the installer script:

```bash
curl -fsSL https://raw.githubusercontent.com/PostHog/tastelab/main/install.sh | sh
```

The script downloads the release archive for your platform, verifies the SHA-256 checksum, and installs the binary to `~/.local/bin/tastelab`.

To choose a specific version or directory, set `TASTELAB_VERSION` or `TASTELAB_INSTALL_DIR`:

```bash
TASTELAB_VERSION=v0.1.0 TASTELAB_INSTALL_DIR=/usr/local/bin sh install.sh
```

### Windows

Download `tastelab-windows-x64.zip` from the [GitHub Releases](https://github.com/PostHog/tastelab/releases) page. Extract `tastelab-windows-x64.exe` and place it in a directory on your `PATH` as `tastelab.exe`.

### Build from source

Install with Cargo:

```bash
cargo install --git https://github.com/PostHog/tastelab
```

## Connect an MCP client

When the agent calls `create_round`, TasteLab starts a local web server on `127.0.0.1:4179` and opens your browser. If port `4179` is busy, TasteLab selects the next open port. Pass `--no-open` to stop automatic browser opening.

### Claude Code

Run the CLI command:

```bash
claude mcp add --transport stdio tastelab -- tastelab mcp
```

To share the configuration in a repository, add `.mcp.json`:

```json
{
  "mcpServers": {
    "tastelab": {
      "command": "tastelab",
      "args": ["mcp"]
    }
  }
}
```

### Codex

Run the CLI command:

```bash
codex mcp add tastelab -- tastelab mcp
```

Or add the server to `~/.codex/config.toml`:

```toml
[mcp_servers.tastelab]
command = "tastelab"
args = ["mcp"]
```

### OpenCode

Add TasteLab to `~/.config/opencode/opencode.jsonc` or a project `opencode.json`:

```json
{
  "mcp": {
    "tastelab": {
      "type": "local",
      "command": ["tastelab", "mcp"]
    }
  }
}
```

### Pi

Add TasteLab to `~/.pi/agent/mcp.json`:

```json
{
  "mcpServers": {
    "tastelab": {
      "command": "tastelab",
      "args": ["mcp"]
    }
  }
}
```

### Cursor

Add TasteLab to `~/.cursor/mcp.json` or `.cursor/mcp.json`:

```json
{
  "mcpServers": {
    "tastelab": {
      "command": "tastelab",
      "args": ["mcp"]
    }
  }
}
```

### Persistent HTTP daemon

To share one browser tab across multiple agent sessions, start the HTTP server:

```bash
tastelab serve --port 4179
```

The web interface runs at `http://127.0.0.1:4179`. The Streamable HTTP MCP endpoint runs at `http://127.0.0.1:4179/mcp`. Point any Streamable HTTP MCP client to that URL.

## Build UIs with TasteLab

### Workflow

1. Ask your coding agent to open a TasteLab round before it writes framework code.
2. Review each item in your browser. Rate sketches with `A` (Accept), `M` (Maybe), or `R` (Reject), click text to edit copy inline, answer calibration questions, or draw on a sketch canvas.
3. Open **Summary & Submit**, choose an overall direction, and click **Submit to agent**.
4. Let the agent run another round if you selected **Wrong direction — rethink from scratch**, or implement the winning direction in your repository.

### Prompt examples

**Explore a new page or onboarding flow**

```text
Use TasteLab before editing any code. I need an onboarding flow for new workspaces. Start with 2 calibration questions (references and information density) plus 3 structurally different layout directions, not small variations of one card.
```

**Sketch a layout yourself**

```text
Before you generate UI variants, open a TasteLab round with a sketch canvas so I can draw the layout I picture for the settings page. Ask 1 question about tone too.
```

**Compare component states or animations**

```text
Use TasteLab to show 4 animation options for the command palette entrance and 1 side-by-side pair comparing compact vs spacious result rows. Wait for my feedback, then build the winner in React.
```

**Tighten UI copy**

```text
Open a TasteLab round for the empty state on the billing page. Include 3 copy variants (direct, technical, friendly) and 2 UI sketches with data-copy-slot attributes so I can edit the headline and button text inline.
```

**Escape a bad direction**

```text
None of the last round felt right. Open a short TasteLab round with a text question for product references, a sketch canvas, and 2 concepts that drop the wizard layout completely.
```

## MCP tools

TasteLab exposes two MCP tools:

- `create_round`: Creates a calibration round with 1 to 12 items, opens or updates the browser tab, and waits until you click **Submit to agent**. Returns verdicts, tags, notes, copy diffs, question answers, and PNG images of user sketches.
- `get_feedback`: Reads the latest draft or submitted feedback for a `round_id` without blocking. Use this tool if a client timeout interrupts `create_round`.

## Supported item kinds

- `ui` and `animation`: Self-contained HTML, CSS, and JavaScript rendered inside `<iframe sandbox="allow-scripts">`. Add `data-copy-slot="<id>"` to any text element to allow inline click-to-edit copy diffs.
- `pair`: Two side-by-side sandboxed iframes with **Prefer A** and **Prefer B** buttons.
- `copy`: Two or three copy variants with inline click-to-edit slots.
- `url`: Embedded preview for local development servers (`http://localhost:<port>` or `http://127.0.0.1:<port>` only).
- `question`: Calibration prompt without verdict buttons. Supports four response types:
  - `text`: Freeform writing for references, URLs, or notes.
  - `single_select` and `multi_select`: Custom option cards with an optional text input.
  - `spectrum`: A 1 to 5 scale between two poles.
  - `sketch`: A drawing canvas with image paste and upload support. TasteLab saves the drawing as a PNG and returns the image directly in the MCP tool result.

## Project styling (optional)

Run `tastelab init` in any repository to create `.tastelab/tastelab.toml`:

```bash
tastelab init
```

Use `.tastelab/tastelab.toml` to declare CSS custom properties (`[tokens.light]` and `[tokens.dark]`), local CSS files (`css_files`), and font URLs (`font_urls`). TasteLab injects these tokens into every sketch iframe. TasteLab rejects any `css_files` path that resolves outside the project directory.

## Security model

- TasteLab binds to `127.0.0.1` only.
- Sketch iframes use `sandbox="allow-scripts"` without `allow-same-origin`. Sketch JavaScript cannot read local REST endpoints.
- `url` items allow `http://localhost:<port>` and `http://127.0.0.1:<port>` only.
- TasteLab canonicalizes each `css_files` path and rejects paths outside the project root.

## Release a new version

1. Update `version` in `Cargo.toml` and commit the change.
2. Create and push a matching tag:

```bash
git tag v0.1.0
git push origin v0.1.0
```

GitHub Actions builds binaries for macOS, Linux, and Windows, runs smoke tests, publishes the GitHub Release, and verifies `install.sh`.
