//! Everything the native shell needs beside the pixels: the user's settings,
//! the session store and the colour tokens.
//!
//! Phase 1 reads settings and owns sessions on disk. No HTTP, no Node, no
//! listener: the UI calls these modules in-process.

pub mod engine_env;
pub mod markdown;
pub mod opencode_info;
pub mod palette;
pub mod persistent;
pub mod pty;
pub mod sessions;
pub mod settings;
pub mod snapshots;
pub mod usage;
pub mod workspace;

// Theme and SessionItem are generated from app.slint via slint::include_modules!()
// They are available as crate::Theme and crate::SessionItem directly
