//! UI-independent application state, typed event bus, command registry, and Tokio runtime bridge.

pub mod commands;
pub mod events;
pub mod github;
pub mod runtime;
pub mod state;

pub use commands::{CommandDescriptor, CommandRegistry, KeymapRegistry};
pub use events::AppEvent;
pub use runtime::AsyncRuntimeBridge;
pub use state::AppCore;
