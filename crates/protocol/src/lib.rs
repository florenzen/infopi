pub mod admin;
mod events;
mod sse;
mod view;

pub use events::{DisplayEvent, EventError};
pub use sse::{SseMessage, SseParser};
pub use view::{
    Detail, DisplaySettings, InstanceId, Language, Layout, Page, PageId, PaneStatus, PaneView,
    Snapshot, TextLine, VersionMismatch,
};

/// both sides refuse to talk on a version mismatch
pub const API_VERSION: u32 = 1;

pub mod paths {
    pub const SNAPSHOT: &str = "/api/v1/display/snapshot";
    pub const EVENTS: &str = "/api/v1/display/events";
}
