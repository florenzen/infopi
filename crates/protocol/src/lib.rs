pub mod admin;
mod events;
mod sse;
mod view;

pub use events::{DisplayEvent, EventError};
pub use sse::{SseMessage, SseParser};
pub use view::{
    Detail, DisplaySettings, InstanceId, Language, Layout, LessonState, Page, PageId, PaneStatus,
    PaneView, Snapshot, TextLine, Timetable, TimetableDay, TimetableLesson, TimetablePeriod,
    TimetableWeek, VersionMismatch,
};

/// both sides refuse to talk on a version mismatch
pub const API_VERSION: u32 = 1;

pub mod paths {
    pub const SNAPSHOT: &str = "/api/v1/display/snapshot";
    pub const EVENTS: &str = "/api/v1/display/events";
    /// the route pattern of [`pane_refresh`]
    pub const PANE_REFRESH: &str = "/api/v1/display/panes/{id}/refresh";

    /// POST: fetch the pane's data now instead of at its next scheduled time
    pub fn pane_refresh(id: &str) -> String {
        PANE_REFRESH.replace("{id}", id)
    }
}
