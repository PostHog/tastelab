<p align="center"><img src="assets/logo.svg" width="96" height="96" alt=""></p>

# tastelab

**Pick UI sketches before your coding agent builds them.**

<a href="https://www.producthunt.com/products/tastelab-2/reviews/new?utm_source=badge-product_review&utm_medium=badge&utm_source=badge-tastelab&#0045;2" target="_blank"><img src="https://api.producthunt.com/widgets/embed-image/v1/product_review.svg?product_id=1434243&theme=neutral" alt="tastelab - Pick&#0032;UI&#0032;sketches&#0032;before&#0032;your&#0032;coding&#0032;agent&#0032;builds&#0032;them | Product Hunt" style="width: 250px; height: 54px;" width="250" height="54" /></a>

tastelab is a free MCP server that runs on your machine. When your coding agent has a UI decision to make, it shows you sketches in a browser tab: two layouts side by side, copy options, or a short question. You pick one, edit the wording, pin comments on the sketch or draw your own. The agent reads your answers and sends the next step. When you click Build this, it builds the version you chose in your codebase.

Works with Claude Code, Codex, Cursor, OpenCode and Pi.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshot-dark.png">
  <img src="assets/screenshot-light.png" alt="tastelab showing two pricing-page sketches side by side, each with a Pick button">
</picture>

<table>
  <tr>
    <td><img src="assets/screenshot-copy.png" alt="Three copy options for a welcome screen, each editable inline"></td>
    <td><img src="assets/screenshot-question.png" alt="A 1 to 5 scale question about how dense the editor should feel"></td>
  </tr>
  <tr>
    <td align="center">Edit copy options inline</td>
    <td align="center">Answer when a sketch can't show it</td>
  </tr>
</table>

## Install

### macOS and Linux

Run the installer script:

```bash
curl -fsSL https://raw.githubusercontent.com/PostHog/tastelab/main/install.sh | sh
```

The script downloads the release archive for your platform, verifies the SHA-256 checksum, and installs the binary to `~/.local/bin/tastelab`.

To choose a specific version or directory, set `TASTELAB_VERSION` or `TASTELAB_INSTALL_DIR`:

```bash
TASTELAB_VERSION=v0.2.1 TASTELAB_INSTALL_DIR=/usr/local/bin sh install.sh
```

### Windows

Download `tastelab-windows-x64.zip` from the [GitHub Releases](https://github.com/PostHog/tastelab/releases) page. Extract `tastelab-windows-x64.exe` and place it in a directory on your `PATH` as `tastelab.exe`.

### Build from source

Install with Cargo:

```bash
cargo install --git https://github.com/PostHog/tastelab
```

### Update

```sh
tastelab update
```

This re-runs the installer into the folder tastelab is installed in, then checks the download's SHA-256. Restart your agent afterwards so it starts the new version. On Windows, download the latest zip from the [releases page](https://github.com/PostHog/tastelab/releases/latest).

tastelab checks GitHub for a newer release at most once a day. When there is one, the browser tab and your agent's log say so. The check sends nothing about you or your projects. Set `TASTELAB_NO_UPDATE_CHECK=1` to turn it off; `DO_NOT_TRACK=1` turns it off too.

## Connect an MCP client

When the agent calls `present_batch`, tastelab starts a local web server on `127.0.0.1:4179` and opens your browser. If port `4179` is busy, tastelab selects the next open port. Pass `--no-open` to stop automatic browser opening.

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

Add tastelab to `~/.config/opencode/opencode.jsonc` or a project `opencode.json`:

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

Add tastelab to `~/.pi/agent/mcp.json`:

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

Add tastelab to `~/.cursor/mcp.json` or `.cursor/mcp.json`:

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

## Build UIs with tastelab

### Workflow

1. Ask your coding agent to start a tastelab session before it writes framework code.
2. Answer the first question or review the first batch in your browser. Rate sketches with `A` (Accept), `M` (Maybe), or `R` (Reject), click text to edit copy inline, or draw on a sketch canvas.
3. Choose the next step:
   - **Next batch →** (`continue`): Sends your answers to the agent. The browser shows **Generating next batch…** while the agent generates the next step in the same session.
   - **Pivot direction** (`pivot`): Tells the agent to leave the current direction and send a different paradigm or calibration question.
   - **Done — build this ✓** (`finish`): Ends the session and tells the agent to implement the winning direction in your repository.
4. Use the step strip at the top of the page to inspect any earlier step in the session.

### Prompt examples

**Explore a new page or onboarding flow**

```text
Use tastelab before editing any code. Start an open-ended session for our workspace onboarding flow. Begin with 2 calibration questions (references and information density), then generate the next steps based on my answers until I click Done.
```

**Sketch a layout yourself**

```text
Start a tastelab session with a sketch canvas so I can draw the layout I picture for the settings page. Use my drawing to generate 3 visual directions in Step 2.
```

**Compare component states or animations**

```text
Start a tastelab session with 3 animation options for the command palette entrance and 1 side-by-side pair comparing compact vs spacious result rows. Refine based on my feedback until I click Done, then build the winner in React.
```

**Tighten UI copy**

```text
Start a tastelab session for the empty state on the billing page. Begin with 3 copy variants (direct, technical, friendly) and 2 UI sketches with data-copy-slot attributes so I can edit the headline and button text inline.
```

## MCP tools

tastelab exposes two MCP tools:

- `present_batch`: Starts a new session (omit `session_id`) or appends the next batch of 1 to 12 items to an existing `session_id`. Opens or updates the browser tab and waits until you click **Next batch →**, **Pivot direction**, or **Done — build this ✓**. Returns `action` (`continue`, `pivot`, or `finish`), verdicts, notes, copy diffs, question answers, and PNG images of user sketches.
- `get_session`: Reads a session's status (`pending`, `generating`, or `finished`) and all batch feedback without blocking. Use this tool if a client timeout interrupts `present_batch`.

## Supported item kinds

- `ui` and `animation`: Self-contained HTML, CSS, and JavaScript rendered inside `<iframe sandbox="allow-scripts">`. Add `data-copy-slot="<id>"` to any text element to allow inline click-to-edit copy diffs.
- `pair`: Two side-by-side sandboxed iframes with **Prefer A** and **Prefer B** buttons.
- `copy`: Two or three copy variants with inline click-to-edit slots.
- `url`: Embedded preview for local development servers (`http://localhost:<port>` or `http://127.0.0.1:<port>` only).
- `question`: Calibration prompt without verdict buttons. Supports four response types:
  - `text`: Freeform writing for references, URLs, or notes.
  - `single_select` and `multi_select`: Custom option cards with an optional text input.
  - `spectrum`: A 1 to 5 scale between two poles.
  - `sketch`: A drawing canvas with image paste and upload support. tastelab saves the drawing as a PNG and returns the image directly in the MCP tool result.

## Project styling (optional)

Run `tastelab init` in any repository to create `.tastelab/tastelab.toml`:

```bash
tastelab init
```

Use `.tastelab/tastelab.toml` to declare CSS custom properties (`[tokens.light]` and `[tokens.dark]`), local CSS files (`css_files`), and font URLs (`font_urls`). tastelab injects these tokens into every sketch iframe. tastelab rejects any `css_files` path that resolves outside the project directory.

## Security model

- tastelab binds to `127.0.0.1` only.
- Sketch iframes use `sandbox="allow-scripts"` without `allow-same-origin`. Sketch JavaScript cannot read local REST endpoints.
- `url` items allow `http://localhost:<port>` and `http://127.0.0.1:<port>` only.
- tastelab canonicalizes each `css_files` path and rejects paths outside the project root.

## Release a new version

1. Update `version` in `Cargo.toml` and commit the change.
2. Create and push a matching tag:

```bash
git tag v0.1.0
git push origin v0.1.0
```

GitHub Actions builds binaries for macOS, Linux, and Windows, runs smoke tests, publishes the GitHub Release, and verifies `install.sh`.
