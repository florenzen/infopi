// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

pub mod admin;
mod events;
mod sse;
mod view;

pub use events::{DisplayEvent, EventError};
pub use sse::{SseMessage, SseParser};
pub use view::{
    Calendar, CalendarColor, CalendarEvent, CalendarInfo, CalendarLabels, Departure, Departures,
    Detail, DisplaySettings, InstanceId, Language, Layout, LessonState, Page, PageId, PaneStatus,
    PaneView, Product, Snapshot, StopLine, TextLine, Timetable, TimetableDay, TimetableLesson,
    TimetablePeriod, TimetableWeek, VersionMismatch, WarningSeverity, Weather, WeatherDay,
    WeatherHour, WeatherIcon, WeatherNow, WeatherWarning,
};

/// both sides refuse to talk on a version mismatch
pub const API_VERSION: u32 = 1;

/// `git describe` output when built with `just build`, the crate version otherwise
pub const VERSION: &str = match option_env!("INFOKIOSK_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

pub mod paths {
    pub const SNAPSHOT: &str = "/api/v1/display/snapshot";
    pub const EVENTS: &str = "/api/v1/display/events";
    /// the route pattern of [`pane_refresh`]
    pub const PANE_REFRESH: &str = "/api/v1/display/panes/{id}/refresh";
    /// the route pattern of [`pane_calendar`]
    pub const PANE_CALENDAR: &str = "/api/v1/display/panes/{id}/calendar";
    /// the route pattern of [`pane_departures`]
    pub const PANE_DEPARTURES: &str = "/api/v1/display/panes/{id}/departures";

    /// POST: fetch the pane's data now instead of at its next scheduled time
    pub fn pane_refresh(id: &str) -> String {
        PANE_REFRESH.replace("{id}", id)
    }

    /// GET: a `Layout::Calendar` with the events of the days `from` until before `to`,
    /// both like `2026-12-01`; 404 for panes that are no calendar or have no data yet
    pub fn pane_calendar(id: &str, from: &str, to: &str) -> String {
        format!("{}?from={from}&to={to}", PANE_CALENDAR.replace("{id}", id))
    }

    /// GET: a `Layout::Departures` from `at` on, like `2026-12-06T17:00` in the kiosk's
    /// time zone; 404 for panes without departures, 502 when the source fails
    pub fn pane_departures(id: &str, at: &str) -> String {
        format!("{}?at={at}", PANE_DEPARTURES.replace("{id}", id))
    }
}
