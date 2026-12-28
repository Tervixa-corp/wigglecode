# Changelog

All notable changes to **Wiggle** (by Tervixa Corporation) are documented in this file.

## [1.6.1] - 2026-12-28

Neutral accent refresh.

### UI & Accents
- Removed the old blue/indigo accent color used as outlines, borders, and accents across the app.
- Replaced it with a neutral gray (#a1a1aa) in the chat effort slider, composer, and overrides.
- Left blue colors in icons unchanged.

## [1.6.0] - 2026-12-27

UI refresh and browser robustness release.

### Window Controls & Top Bar
- Moved window controls into the top-left leading slot.
- Added macOS-style traffic lights (close, minimize, zoom) with dark and light mode colors and an unfocused grey state.
- Topbar brand is now letters-only; the icon fades out during the splash animation.

### Chat Composer & Text
- Set the dark-mode chat composer background to #1e1e1e.
- Changed the text color to #dcdcdc with matching muted and faint tokens.
- Replaced the send button graphic with a visible arrow glyph.

### New Tab & Sidebar
- Redesigned the new tab page with a search bar, an Open header, and four cards.
- Removed the worktree icon next to chats.
- Removed the explorer header, the MCP card, the workspace overview panel, and the Google Search card.
- Sidebar toggles now use the grey highlight.

### Browser Automation
- Fixed checkbox toggle behavior in the browser runtime.
- Browser open now honors bridge errors and skips the headless fallback.
- Updated the in-app browser tool documentation.

### Scrollbars & Splash
- Hidden scrollbars in chat and transcript areas.
- Updated splash animation for the letters-only lockup.

## [1.5.1] - 2026-12-23

Background auto-update release.

### Auto-Updates
- Updates now download automatically in the background (14-thread high-speed download).
- Frequent background checks for new `latest.json` releases.
- Left sidebar shows "New version Available" with a "More details" button.
- "More details" opens the update & restart prompt with changelog and version details.
- Removed the manual download prompt; only update & restart prompt remains.

## [1.5.0] - 2026-12-23

Browser automation and UI cleanup release.

### Built-in Agent Browser
- Added full in-app WebView2 automation tools: open, search, inspect, click, type, press key, hover, select, scroll, wait, history and evaluate.
- Added an animated "Wiggle Ace" cursor that shows clicks, typing and scrolling inside the Browser pane.
- Chat mode still blocks all browser actions.

### UI Fixes
- Removed the Back/Forward arrows and the project/branch pill from the top bar.
- Removed the oval ring around the Wiggle logo.
- Fixed the active Code/Chat toggle contrast in dark and light themes.
- Moved the right panel resize handle into the middle of the pane gap so it is always easy to grab.

## [1.4.0] - 2026-12-22

Maintenance release with user edits across core, UI, and packaging.

## [1.3.0] - 2026-12-22

Full comparison vs. `v1.2.0` (`132fcf0`): **13 modified files** (`+1,483 / -130` lines) + **1 new Rust module** (`crates/wiggle-core/src/updater.rs`).

### Automatic GitHub Updates (`latest.json`)
- **Built-in Auto-Updater (`crates/wiggle-core/src/updater.rs`)**: Automatically checks `https://github.com/Tervixa-corp/wigglecode/releases/latest/download/latest.json` (with fallback to `raw.githubusercontent.com/.../main/latest.json`) on every launch.
- **Secure Downloads & Verification**: Enforces HTTPS + GitHub host allowlisting across fetches, redirects, and downloads, streams atomically to `%TEMP%\wiggle-updates`, enforces a 1 GB safety limit, and verifies byte size and SHA-256 checksums before install.
- **Self-Install & Relaunch**: On Windows, launches the verified NSIS installer silently (`/S`) via a hidden detached helper and automatically relaunches `Wiggle.exe` after cleanly saving sessions and shutting down engines.
- **Auto-Update Download Popup & Settings UI (`overlays.js`, `app.js`, `studio.css`, `ui_model.rs`, `main.rs`)**: Added a zero-flicker glass download popup with live progress bar, byte readout, release notes, and 3-second auto-install countdown (**Install & Restart**, **Hide / Later**, **Cancel**, **Retry Download**, **Release Page**), plus an **Automatic Updates** row in **Settings → Apps & downloads**.
- **Release Pipeline (`release.yml`)**: Automatically generates and attaches `latest.json` containing SHA-256 checksums, sizes, changelog notes, and URLs for all 9 multi-platform release artifacts.

### Isolation, Project Management & Chat Effort Slider
- **Strict Chat vs Code Isolation**: Separated Chat and Code sessions, tabs, archived rows, sidebar groups (`Chats` / `Workspaces`), and memory extraction.
- **Project Deletion & Ghost-Project Fixes**: Fixed project delete confirmation races, kept users in their current mode on delete, and eliminated automatic ghost-project recreation paths.
- **Chat Effort Slider Popover**: Locked Chat mode to `kilo-auto/free` (hiding the model picker/name) and added an enlarged (`340px`), left-aligned, slidable 4-stop effort selector (`Instant`, `Balanced`, `High`, `Max`) with a smooth moving thumb that stays open while dragging or clicking inside.

---

## [1.2.0] - 2026-12-20

Full comparison vs. `v1.1.0` (`77170ab`): **25 modified files** (`+6,478 / -872` lines before doc/version updates) spanning 14 commits (`9b6764e..db97820`) plus the complete standalone Chat Mode overhaul and security hardening pass.

### Standalone Chat Mode (True Separation from Code Mode)
- **Projectless Chats & Separated Navigation (`main.rs`, `ui_model.rs`, `app.js`, `overlays.js`, `studio.css`)**:
  - Exempted Chat mode from the `New project` modal in both Rust and JS so first messages work immediately without creating a project folder.
  - Added `workspaceMode` on `SessionItem`, separated **Chats** (`New chat`, no fake folder wrapper or git-fork icon) from Code **Workspaces**, removed workspace/branch breadcrumbs from the Chat topbar, and cleaned up empty-`workspaceMode` legacy Code session classification.
  - Fixed `#right-explorer-el` CSS hiding so **Web Preview** (`0`), **Usage** (`4`), and the new **Artifacts** panel (`7`) work live in Chat mode while **Files** (`1`), **Term** (`2`), **Diff** (`3`), and **Skills** (`5`) stay hidden.
  - Tailored the Chat command palette, Actions menu (**Copy full conversation**, **Export chat (.md)**), and Help modal (hides `@file` hint in Chat).
- **Hard Engine-Side Chat Permissions Lock (`engine_env.rs`, `fast_chat.rs`, `mcp_server.rs`, `main.rs`, `wiring.rs`)**:
  - Default-denied `agent.chat.tools` (`"*": false`) with explicit locks on all filesystem, edit, write, patch, shell, spawn, LSP, skill, question, and mutating `wiggle_*` tools — keeping only `webfetch` and `websearch` on the ACP Chat agent.
  - Restricted `fast_chat` exclusively to zero-filesystem helpers (`web_search`, `web_fetch`, `create_artifact`, `suggest_followups`), refusing every mutating/shell/filesystem tool call before execution with `"Chat mode cannot change files or run commands. Switch to Code mode."`.
  - Added fail-closed live UI-bridge Chat-mode enforcement inside `mcp_server.rs` (`is_chat_mode_live` + `WIGGLE_CHAT_MODE=1`) and blocked `terminal_run`, `terminal_read`, `terminal_echo`, `browser_open`, `browser_actuate`, `ui_open`, and `memory_save` on the GUI bridge in Chat mode.
  - Disabled `@file` mentions, inline `!` shell commands, `/undo`, `/redo`, `/review`, and `/persistent` in Chat mode; updated the Chat system prompt to state clearly that Chat has no filesystem, cannot read/edit/write/run anything, must not show diffs or claim edits were applied, and should point to Code mode for changes.
  - Fixed `is_chat_permission_blocked` false positives on web queries/URLs containing words like `readme` or `reddit`, while restoring strict danger checks (including underscore tool names such as `write_file`, `edit_file`, `apply_patch`, `str_replace`, `delete_file`, and `remove_file`).
  - Stopped `chat_prompt_needs_acp_mcp` from silently hijacking normal Chat prompts mentioning `"browser pane"` or `"terminal pane"` to ACP without history.
- **In-Memory Artifacts, Offline Mermaid SVG & Citations (`fast_chat.rs`, `sessions.rs`, `transcript.rs`, `markdown.js`, `explorer.js`, `studio.css`, `icons.js`)**:
  - Added zero-disk **`create_artifact`** tool (`html`, `svg`, `mermaid`, `markdown`, `csv`, `json`) with unique IDs, capped at 20 artifacts / 2 MiB per session and persisted in `sessions.json`.
  - Auto-detected fenced `html`/`htm`, `svg`, `mermaid`/`mmd`, and `csv` blocks in Chat assistant prose as clickable inline Artifact Cards (Code mode `<pre><code>` blocks remain untouched), with `Enter`/`Space` keyboard activation.
  - Added right-side **Artifacts** tab (`right_tab = 7`) featuring:
    - CSP-locked sandboxed iframes (`sandbox="allow-scripts"` for HTML, `sandbox=""` for SVG, `referrerpolicy="no-referrer"`, no `allow-same-origin` or network/form exfiltration).
    - Formatted **Markdown** preview (`renderMarkdownDocument()` with balanced-paren safe links, tables, lists, blockquotes, and dynamic backtick fences).
    - Zero-network offline **Mermaid** SVG renderer (`flowchart`/`graph` `TD`/`TB`/`LR`/`RL`/`BT` + `sequenceDiagram`, escaped SVG `<text>`, dual-theme CSS variables, `Code` toggle fallback).
    - RFC-4180 **CSV** table parser with HTML escaping and 200-row truncation notice.
    - Preview/Code toggle, Copy, and async native Download dialog (`core::workspace::save_file`).
  - Fixed `exec_web_search` to return real result URLs (skipping DuckDuckGo redirect links), added strict `digits + ". "` source parsing (`parse_web_sources_from_tool_update`), clickable **Web Sources** citation pills, and fixed `transcript.rs` + `markdown.js` regex classification so lookup steps render cleanly as `Searched the web` / `Fetched web page` / `Created artifact`.
- **Contextual Follow-Ups, Multimodal Vision & Async LLM `/compact` (`providers/mod.rs`, `openai_compat.rs`, `fast_chat.rs`, `runner.rs`, `swarm.rs`, `tui.rs`)**:
  - Added model-driven **`suggest_followups`** tool (up to 3 answer-specific chips, persisted per session) replacing static Chat placeholders.
  - Added backward-compatible `image_urls: Vec<String>` (`#[serde(default)]`) on `ChatMessage` and `SavedChatMessage`, encoding `<= 4 MiB` PNG/JPEG/WebP/GIF attachments as `image_url` data URLs for vision-capable models and falling back cleanly for text-only models.
  - Added dedicated non-blocking async LLM **`/compact`** summarization task (20s timeout, zero tools, `max_tokens: 800`, `turn_epoch` guard) with automatic fallback to mechanical pruning on error/timeout.
  - Fixed the `404 | 502 | 503` operator-precedence bug in `fast_chat.rs`, gated `include_reasoning` on `supports_reasoning`, and removed unreachable `list_dir`/`read_file` tool arms and unused `BgTaskEvent::InlineShell*` variants (zero compiler warnings).
- **Read-Only Attachments, Full Message Actions & Clean Code Handoff (`workspace.rs`, `wiring.rs`, `app.js`, `markdown.js`, `overlays.js`)**:
  - Added clickable **Attachment Copy Viewer** modal (`"Attached copy (not the live file)"`) backed by strict allowlisted, 64 KiB UTF-8-safe `read_attachment_copy_preview`.
  - Added drag-and-drop for non-image native files via `attach_dropped_file` (with text-only filter on the WebView2 `readAsText` fallback so binaries never paste mojibake), defaulted Chat's paperclip picker to `Downloads` without an open project, and kept ACP `question` prompts interactive so Chat never stalls.
  - Added **Regenerate** on the latest reply, fixed **Edit** on any earlier turn to rewind by exact `turn_id` (and truncate `session.fast_chat_history` even when `rt.fast_chat` is `None`), persisted thumbs `block_feedback` in `sessions.json`, and added **Copy full conversation** + **Export chat (.md)** using dynamic backtick fences.
  - Upgraded **`Send this plan to a code chat`** to always open a **brand-new Code session** (`workspace_mode = "code"`) leaving the original Chat session untouched and preserving 100% raw Markdown (headings, lists, tables, dynamic code fences).
  - Replaced Code mode's whimsical spinner in Chat mode with a calm indicator (`Thinking…`, `Searching the web…`, `Fetching web page…`, `Drafting artifact…`, `Writing response…`); Code mode's starburst/whimsy timeline stays unchanged.

### New Project Flow, Sidebar Context Menus & UI Fixes
- **New Project Dialog (`c1166f8`, `39d62d3`, `e08f133`)**: Prompt users to create or pick a project on the first Code-mode message when no explicit project is active (rejecting bare home directories as implicit projects), keep the dialog open while typing, add refined template options, and fix modal backdrop flicker/blur/timing (`npScrimIn`/`npPanelIn` smooth enter & exit transitions).
- **Startup Splash Toggle (`e08f133`)**: Added **Show startup splash screen** toggle in Settings and fixed the black-screen issue when disabled by removing `#wiggle-splash` cleanly.
- **Sidebar Context Menus & Delete Confirmations (`87bc67c`, `0c4b392`, `f313e50`, `b17951e`, `5a84399`, `90ff871`, `106e3a1`)**: Added right-click context menus (`mousedown` in WebView2) for sidebar sessions and projects with working actions, keyboard shortcuts, neutral gray styling (`wiggle_overrides.css` loaded cleanly), and confirmation dialogs before deleting sessions or projects.
- **Prompt & Readability Refinements (`9b6764e`, `c1879f3`, `55d38ca`)**: Increased chat transcript line spacing, added concise plain-language final-summary rule to Chat/Code prompts, and dropped unnecessary `wiggle_context` boilerplate injection so only the user's prompt is sent.

### Security Hardening
- **SSRF Protection (`fast_chat.rs`)**: Added `validate_public_http_url` blocking loopback, RFC1918, CGNAT, link-local, metadata, IPv6 ULA/mapped, non-canonical numeric hosts, and private DNS resolutions before/after `web_fetch`; enforced lowercase `http://`/`https://` checks and percent-encoded Wikipedia URLs.
- **Command & Path Injection Fixes (`workspace.rs`, `wiring.rs`)**: Eliminated PowerShell string interpolation in `save_file` (static script reading `$env:WIGGLE_SAVE_NAME` / `$env:WIGGLE_SAVE_TITLE`), moved exports/downloads off the UI thread with Windows reserved-name sanitization (`CON`/`PRN`/`AUX`/`NUL`/`COM1–9`/`LPT1–9`), strictly restricted `open_external` to `http://`/`https://`, blocked UNC paths in `resolve_workspace_html_preview` before `canonicalize()` (preventing SMB NetNTLMv2 leaks), and enforced `safe_join` + canonical root confinement in `pick_mention_file`.

---

## [1.1.0] - 2026-12-14

Full comparison vs. `v1.0.0` (`0c1ff0a`): **25 modified core files** (`+7,851 / -954` whitespace-ignored lines) + **4 new Rust modules** (`engine_env.rs`, `persistent.rs`, `mcp_server.rs`, `ui_bridge.rs`).

### Major New Systems & Engine Architecture
- **Wiggle-Owned Isolated Engine Environment (`crates/wiggle-ui/src/core/engine_env.rs`)**: Isolates the bundled OpenCode engine under Wiggle's own runtime config, system prompts, and MCP registrations so Wiggle identifies strictly as Wiggle and never depends on external global OpenCode configuration or personal instructions.
- **Built-in Wiggle MCP Server (`crates/wiggle-ui/src/mcp_server.rs`) & UI Bridge (`crates/wiggle-ui/src/ui_bridge.rs`)**: Wires Wiggle's integrated WebView2 browser, DOM inspection/interaction tools, workspace tools, and skills directly to the AI engine.
- **Autonomous Persistent Mode (`crates/wiggle-ui/src/core/persistent.rs`)**: Added `Persistent` execution mode alongside `Build` and `Plan` for uninterrupted multi-cycle autonomous engineering (up to 48+ hours) with keep-awake handling, cycle journal/ledger persistence, pause/resume/stop controls, and live status HUD.
- **Real Per-Model Official Thinking Efforts (`crates/wiggle-ui/src/engine/acp.rs`, `main.rs`, `ui_model.rs`)**: Added `probe_all_model_efforts` directly against OpenCode ACP (`session/set_config_option` with `configId: "model"`). Hovering any model row now shows **only** the exact thinking effort levels supported by that model (e.g. `Low`/`High`/`Max`/`Default`, `None`/`High`/`Default`, or hidden for models with no thinking levels).
- **Wired Local Permissions Enforcement (`main.rs`, `wiring.rs`)**: ACP `session/request_permission` now strictly obeys all three permission modes:
  - **Request Review (`suggest`)**: Auto-approves strictly read-only operations and prompts before edits, writes, deletes, or shell commands.
  - **Auto (`auto`)**: Auto-approves normal workspace operations and prompts on destructive commands (`rm -rf`, `Remove-Item -Recurse`, `git push --force`, `git reset --hard`, `DROP TABLE`, etc.).
  - **Turbo (`turbo`)**: Auto-approves all non-question tool calls and commands with zero restrictions.

### UI & Layout Redesign
- **Renamed to `Wiggle` & Fixed Installer Icon (`packaging/wiggle.nsi`)**: Simplified product name and shortcut/binary naming from `Tervixa Wiggle` to `Wiggle` and fixed icon staging.
- **Removed Left Slim Dock**: Moved **Theme**, **Notifications**, **Settings**, **Help**, and **Account** icons into a crisp utility row directly above the **Usage remaining** bar inside the left sidebar footer; sidebar now sits flush against the left edge.
- **Sidebar Usage Remaining Bar**: Replaced the daily login/streak footer with a thick `9px` rounded progress bar displaying percentage on the left, `Usage remaining:` label above, and a dynamic green → yellow → orange → red gradient fill based on remaining quota.
- **Floating Settings Modal Popup**: Converted Settings from a full tab replacement into a centered rounded floating modal (`960×680`) over the live workspace with subtle background blur (`6px` backdrop / `2px` shell blur), single close button, and click-outside dismissal.
- **Reference-Style Model Selector**: Added exact inline company/model brand SVG icons (Gemini, Claude, DeepSeek, OpenAI/GPT, Qwen, GLM, MiMo/Xiaomi, MiniMax, Mistral, Meta/Llama, xAI/Grok, Kimi/Moonshot, Tencent Hunyuan/HY, Perplexity, Cohere, Big Pickle, Flint, Iceman), stripped `opencode/` and `Free` prefixes/suffixes, kept the active model in place instead of jumping to the top, added cascading blur+morph Thinking Effort submenu on hover for any model, and clicking an effort on a non-selected model switches to that model and sets that effort.
- **Reference-Style Local Permissions Popover**: Replaced the old `Local` popover with the sleek `Local Permissions` selector (`Request Review`, `Auto`, `Turbo`) with icons, descriptions, and active checkmark.
- **Light & Dark Theme Polish**: Fixed `.mode-pills` dark background leak in Light Theme (`Code / Chat`, `Build / Plan / Persistent`), aligned user message bubbles with the left sidebar grey surface, added distinct real colors to tool cards / intent pills / dock icons, and removed redundant chrome (`[W] Wiggle` badge above assistant replies, `Wiggle Engine ... ready` hero pill, and bottom composer status line).
- **Home Screen Spacing & Startup Behavior**: Increased vertical/horizontal breathing room strictly inside the Home chat screen and stopped showing an empty `"New chat"` draft in the sidebar before the user sends a prompt.
- **Scroll Container Reliability**: Added `min-height: 0; overscroll-behavior: contain; -webkit-overflow-scrolling: touch;` across nested scrollable panes (chat, settings, model selector, files, diffs, skills).

### Antigravity Timeline & Claude Code Spinner
- **Antigravity Chronological Turn Timeline (`crates/wiggle-ui/web/markdown.js`)**:
  - Unwrapped Rust pre-grouped `grp_4_*` / `grp_6_*` entries (`"Explored 3 items 3 ops"`) into clean individual steps with zero duplicate labels (`execute execute`).
  - Combined consecutive tool bursts between intermediate replies into sleek single collapsed summary lines (`Explored files, ran command, edited file ›`).
  - Kept all groups and individual tool rows (`Edited <file>`, `Ran command`, `Thought`) **strictly collapsed by default** (`transcript.rs` `expanded: false`) — manual expand only.
  - Hidden `Working <time>` while running; `Worked for <time>` displays only after all work finishes.
  - Filtered session compaction entries/notices out of the transcript stream.
  - Fixed trailing `Thought` summary-swallowing bug so full summaries written before a brief trailing thought + closing line remain completely visible.
  - Enlarged working progress typography (`14px`) and made intermediate & final AI replies larger, heavier, and crisp white (`15px–15.5px`, `font-weight: 500`).
- **Claude Code Starburst & Whimsical Shimmer (`app.js`, `studio.css`)**:
  - Replaced the orbiting ball with a bold `22px` geometric SVG starburst (`· ✢ ✳ ✶ ✻ ✽` cadence) paired with 102 cycling whimsical verbs and left-to-right character shimmer sweep.
  - Ensured only **one** live starburst + blabbering indicator is ever shown (at the top before work starts, moving strictly to the bottom once replies or steps appear).

### Motion & Animation Engine
- **Home-Only Rotating Google/Gemini Rainbow Glow**: Implemented a dual-layer masked `conic-gradient` border (`::before`) and breathing outer ambient halo (`::after`) around `.studio-home .composer-box` strictly on the Home / New Chat screen, with smooth fade-in (`680ms–760ms`) and fade-out, zero bleed onto the interior of the chat box, and instant turn-off on send.
- **Message Send Bubble Detach & Glide Down**: Sending a prompt detaches a matching floating bubble that arcs cleanly into the chat lane while Home elements fade out smoothly and the composer glides down to its bottom-docked position.
- **Fluid Word-Cascade AI Text Streaming**: Replaced flat per-character opacity fading with atomic whole-word `.stream-word` ink-materialize morphs (`blur(6px) → 0`, subtle lift & iris tint settle), preserving native kerning/wrapping and surviving session compaction/block updates without abruptly cutting off.
- **Sidebar Session Hover Sweep**: Added smooth `translateX(4px)` glide and animated left accent bar on `.sidebar-thread`.

### Packaging & Multi-Platform Release
- Upgraded `.github/workflows/release.yml` to build and publish releases for **Windows x64** (NSIS Setup `.exe` + Portable `.zip`), **macOS Apple Silicon (`arm64`)** (`.dmg` + `.zip`), **macOS Intel (`x64`)** (`.dmg` + `.zip`), and **Linux x64** (`.tar.gz`, `.deb` + `.AppImage`), each bundling the matching official OpenCode engine binary. One shared version input drives every job, and the release is published only when all platforms succeed.

## [1.0.0] - Initial Release
- Initial standalone Windows desktop release (`Tervixa-Wiggle-1.0.0-Setup.exe`) with Rust + WebView2 UI, ConPTY terminal, workspace explorer, git diffs, settings, and bundled `opencode.exe`.
