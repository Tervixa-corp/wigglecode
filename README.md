# wigglecode — Local-First AI Coding Workstation & Autonomous Agent

[![Release](https://img.shields.io/github/v/release/Tervixa-corp/wigglecode?style=flat-square&color=6366f1)](https://github.com/Tervixa-corp/wigglecode/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20macOS%20%7C%20Linux-10b981?style=flat-square)](https://github.com/Tervixa-corp/wigglecode/releases/latest)
[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust%20%2B%20WebView2%2FWebKit-f97316?style=flat-square)](https://www.rust-lang.org/)

**wigglecode** is a fast, local-first **AI coding workstation** and **autonomous software engineering agent** built by **Tervixa Corporation** ([tervixa.in](https://tervixa.in)).

wigglecode wraps an isolated, bundled AI coding engine inside a sleek native desktop workbench (Rust + `tao` + `wry` WebView2 / WebKit) with **no exposed local HTTP listener**, built-in **MCP server** wiring, an **embedded live browser**, interactive **terminal**, **git diff review**, **Persistent 48h+ autonomous mode**, **per-model official thinking effort levels**, and an **Antigravity-inspired collapsible timeline** paired with a **Claude Code-style starburst spinner**.

---

## Download Latest Release (`v1.1.0`)

Grab the right installer or archive for your PC from [**GitHub Releases**](https://github.com/Tervixa-corp/wigglecode/releases/latest):

| Platform | Architecture | Package |
|---|---|---|
| **Windows 10/11** | x64 | `Wiggle-1.1.0-Setup.exe` (Recommended installer, bundles engine) |
| **Windows 10/11** | x64 | `Wiggle-1.1.0-Windows-x64-Portable.zip` |
| **macOS** | Apple Silicon (`M1/M2/M3/M4`, `arm64`) | `Wiggle-1.1.0-macOS-arm64.dmg` / `.tar.gz` |
| **macOS** | Intel (`x64`) | `Wiggle-1.1.0-macOS-x64.dmg` / `.tar.gz` |
| **Linux** | x64 (`x86_64`) | `Wiggle-1.1.0-Linux-x64.tar.gz` |

See [CHANGELOG.md](CHANGELOG.md) for the complete list of changes between `v1.0.0` and `v1.1.0`.

---

## Key Features

- **Standalone & Isolated Engine (`engine_env.rs`)** — Bundles the OpenCode CLI engine cleanly under wigglecode's own runtime config and system prompts; works out of the box without needing a separate global OpenCode install.
- **Built-in MCP Server & Live Browser (`mcp_server.rs`, `ui_bridge.rs`)** — Embedded WebView2/WebKit browser pane right beside the chat with DOM/accessibility inspection and interactive actions wired directly to the AI agent.
- **Autonomous Persistent Mode (`persistent.rs`)** — Select `Build`, `Plan`, or `Persistent` to let wigglecode analyze, invent, edit, build, and verify continuously across cycles (48+ hours) with pause/resume/stop controls and a journal/ledger.
- **Real Per-Model Thinking Effort Levels** — Dynamically queries exact supported thinking efforts directly from OpenCode ACP (`low`, `medium`, `high`, `max`, `none`, `default`) per model. Hover any model row to pick its thinking effort and switch models in one click.
- **Enforced Local Permissions** — Three wired ACP permission modes right in the chat box:
  - **Request Review**: Auto-approves strictly read-only operations and prompts before edits, writes, deletes, or shell commands.
  - **Auto**: Auto-approves normal workspace tasks while prompting on destructive commands.
  - **Turbo**: Auto-approves all tool calls and commands with no restrictions.
- **Antigravity Collapsible Timeline & Claude Code Starburst** — Clean grouped step summaries (`Explored files, ran command, edited file ›`), manual-only expansion, `Worked for <time>` after completion, full summary preservation, bold `22px` starburst spinner with cycling whimsical verbs, and crisp word-cascade AI streaming.
- **Premium Motion & Dual Themes** — Floating blurred Settings modal popup, Home-only rotating Google/Gemini rainbow border glow, parabolic bubble-drop send animation, composer glide-down transition, dark obsidian & alabaster light themes, and colored tool icons.
- **Full Developer Workbench** — Interactive terminal (ConPTY on Windows, pipe fallback on Unix), workspace file tree & preview, git branches/worktrees, unified & split inline diffs with review comments, quota/usage remaining bar, skills library, and notifications.

---

## Build from Source

### Prerequisites
- **Rust stable** (`rustup.rs`)
- **Windows**: Visual Studio Build Tools or GNU toolchain (`w64devkit`), NSIS (optional for installer)
- **macOS**: Xcode Command Line Tools
- **Linux (Ubuntu/Debian)**:
  ```sh
  sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libayatana-appindicator3-dev librsvg2-dev pkg-config libssl-dev
  ```

### Run & Test
```sh
# Build & launch desktop workbench
cargo run --release --manifest-path crates/wiggle-ui/Cargo.toml

# Run unit tests
cargo test --manifest-path crates/wiggle-ui/Cargo.toml
```

---

## Repository Structure

```text
crates/wiggle-ui/      Native desktop workbench (Rust + tao/wry WebView2/WebKit)
crates/wiggle-core/    Shared engine types and provider catalog handling
crates/wiggle-memory/  Local SQLite memory store
crates/wiggle-browser/ Readable web page extraction
crates/wiggle-cli/     Terminal client
bundled-skills/        Built-in Agent Skills (SKILL.md)
packaging/             Windows NSIS installer script & app icon
.github/workflows/     Multi-platform CI & GitHub Release automation
```

---

## Keywords & Discovery

`ai-coding-agent` · `ai-workstation` · `ai-ide` · `autonomous-coding-agent` · `local-first` · `rust-desktop-app` · `webview2` · `mcp-server` · `opencode` · `acp` · `developer-tools` · `code-assistant` · `windows` · `macos` · `linux` · `tervixa`

---

## License

MIT License. Developed by **Tervixa Corporation** ([tervixa.in](https://tervixa.in)).
