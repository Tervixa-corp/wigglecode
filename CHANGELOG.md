# Changelog

All notable changes to **Wiggle** (by Tervixa Corporation) are documented in this file.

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
