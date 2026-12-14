//! AI engine integration.
//!
//! The agent loop is opencode's, reached over ACP on a pipe. Nothing here
//! listens on a socket.

pub mod acp;
pub mod fast_chat;
pub mod worker;

#[allow(unused_imports)]
pub use fast_chat::{
    context_window_for_model, FastChatConfig, FastChatEffort, FastChatHandle, KiloFreeModel,
    SavedChatMessage, SavedToolCall,
};
