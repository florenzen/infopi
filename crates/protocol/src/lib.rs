pub mod admin;
mod events;
mod sse;
mod view;

pub use events::{DisplayEvent, EventError};
pub use sse::{SseMessage, SseParser};
pub use view::{
    Calendar, CalendarColor, CalendarEvent, CalendarInfo, CalendarLabels, Detail, DisplaySettings,
    InstanceId, Language, Layout, LessonState, Page, PageId, PaneStatus, PaneView, Snapshot,
    TextLine, Timetable, TimetableDay, TimetableLesson, TimetablePeriod, TimetableWeek,
    VersionMismatch,
};

/// both sides refuse to talk on a version mismatch
pub const API_VERSION: u32 = 1;

pub mod paths {
    pub const SNAPSHOT: &str = "/api/v1/display/snapshot";
    pub const EVENTS: &str = "/api/v1/display/events";
    /// the route pattern of [`pane_refresh`]
    pub const PANE_REFRESH: &str = "/api/v1/display/panes/{id}/refresh";
    /// the route pattern of [`pane_calendar`]
    pub const PANE_CALENDAR: &str = "/api/v1/display/panes/{id}/calendar";

    /// POST: fetch the pane's data now instead of at its next scheduled time
    pub fn pane_refresh(id: &str) -> String {
        PANE_REFRESH.replace("{id}", id)
    }

    /// GET: a `Layout::Calendar` with the events of the days `from` until before `to`,
    /// both like `2026-12-01`; 404 for panes that are no calendar or have no data yet
    pub fn pane_calendar(id: &str, from: &str, to: &str) -> String {
        format!("{}?from={from}&to={to}", PANE_CALENDAR.replace("{id}", id))
    }
}
