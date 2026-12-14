# Wiggle project guidance

Keep the workbench flat and monochrome. Never add gradients or decorative glow.

The desktop workbench is a Rust + Edge WebView2 (`tao` + `wry` custom protocol `wiggle://` / `http://wiggle.localhost` with zero network port opened) app in `crates/wiggle-ui` implementing the Tervixa Wiggle desktop interface; it never opens a local HTTP listener and drives the bundled AI engine over `stdio` ACP and local interactive shells over Windows ConPTY. Do not hand filesystem or shell access to the UI or the engine without the workspace path jail, and do not open external targets that are not `http(s)` URLs or existing local `.html` files. Be explicit in the UI and documentation about functionality that is not implemented.

For changes in `crates/wiggle-ui` run `cargo test` and `cargo clippy --all-targets` (plus
`cargo check` while iterating). For changes in the root workspace run `cargo test --workspace`.
