// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use serde::{Deserialize, Serialize};

use crate::API_VERSION;

// Unknown fields are ignored rather than rejected, so a newer server can add
// fields within the same API version without breaking older clients.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub api_version: u32,
    pub settings: DisplaySettings,
    pub pages: Vec<Page>,
}

impl Snapshot {
    pub fn new(settings: DisplaySettings, pages: Vec<Page>) -> Self {
        Self {
            api_version: API_VERSION,
            settings,
            pages,
        }
    }

    pub fn check_version(&self) -> Result<(), VersionMismatch> {
        if self.api_version == API_VERSION {
            Ok(())
        } else {
            Err(VersionMismatch {
                expected: API_VERSION,
                received: self.api_version,
            })
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("display API version mismatch: expected v{expected}, received v{received}")]
pub struct VersionMismatch {
    pub expected: u32,
    pub received: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplaySettings {
    pub language: Language,
    pub blank_timeout_seconds: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    De,
    En,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PageId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct InstanceId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub id: PageId,
    pub title: String,
    pub panes: Vec<PaneView>,
}

/// all text already translated and formatted in the configured time zone
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneView {
    pub instance_id: InstanceId,
    pub title: String,
    pub status: PaneStatus,
    pub layout: Layout,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneStatus {
    pub updated_at_text: Option<String>,
    pub stale: bool,
    pub error_text: Option<String>,
    /// the pane fetches on a schedule, so a refresh can be asked for
    #[serde(default)]
    pub refreshable: bool,
    /// a fetch is running
    #[serde(default)]
    pub refreshing: bool,
}

/// one variant per layout kind the display client can draw; new kinds come with the panes that need them
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Layout {
    Text { lines: Vec<TextLine> },
    Timetable(Timetable),
    Calendar(Box<Calendar>),
    Departures(Box<Departures>),
    Weather(Box<Weather>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextLine {
    pub text: String,
    pub detail: Option<Detail>,
}

/// shown in the details overlay; part of the view model, so opening it needs no request
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    pub title: String,
    pub lines: Vec<String>,
}

/// weeks the display can page through, without asking the server
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timetable {
    pub weeks: Vec<TimetableWeek>,
    /// index of the week to show, and to return to
    pub current: u32,
}

/// days as columns, periods as rows, lessons placed on that grid
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimetableWeek {
    pub days: Vec<TimetableDay>,
    pub periods: Vec<TimetablePeriod>,
    pub lessons: Vec<TimetableLesson>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimetableDay {
    pub label: String,
    pub today: bool,
    /// across the whole column, like the name of a holiday
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimetablePeriod {
    pub label: String,
    /// the start time
    pub time: String,
}

/// Placed by indexes into `days` and `periods`. Lessons at the same time split the
/// cell into `lanes` side by side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimetableLesson {
    pub day: u32,
    pub period: u32,
    /// how many periods it covers
    pub span: u32,
    pub lane: u32,
    pub lanes: u32,
    pub subject: String,
    /// may be empty, like when the source hides teachers
    pub teacher: String,
    pub room: String,
    pub state: LessonState,
    /// it has a note, like an announced test
    pub note: bool,
    pub detail: Detail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonState {
    Regular,
    /// a substitution, another room or another time
    Changed,
    Cancelled,
}

/// The events of a date range; the display lays out its views itself. Days outside the
/// range it asks for with [`crate::paths::pane_calendar`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendar {
    pub calendars: Vec<CalendarInfo>,
    /// the first day covered, like `2026-11-01`
    pub from: String,
    /// the day after the last day covered
    pub to: String,
    pub today: String,
    pub labels: CalendarLabels,
    /// sorted by start; one entry per occurrence of a repeating event
    pub events: Vec<CalendarEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarInfo {
    pub name: String,
    pub color: CalendarColor,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalendarColor {
    #[default]
    Blue,
    Green,
    Red,
    Orange,
    Purple,
    Teal,
    Pink,
    Yellow,
}

impl CalendarColor {
    pub const ALL: [Self; 8] = [
        Self::Blue,
        Self::Green,
        Self::Red,
        Self::Orange,
        Self::Purple,
        Self::Teal,
        Self::Pink,
        Self::Yellow,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Green => "green",
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Purple => "purple",
            Self::Teal => "teal",
            Self::Pink => "pink",
            Self::Yellow => "yellow",
        }
    }
}

/// names in the configured language, so the display can label any day
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarLabels {
    /// short, from Monday
    pub weekdays: Vec<String>,
    /// from January
    pub months: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarEvent {
    /// index into `calendars`
    pub calendar: u32,
    pub title: String,
    pub all_day: bool,
    /// in the kiosk's time zone: `2026-12-05T18:30`, or `2026-12-05` for all-day events
    pub start: String,
    /// exclusive, in the same form as `start`
    pub end: String,
    pub detail: Detail,
}

/// The departures from one stop, sorted by time. Other times the display asks for with
/// [`crate::paths::pane_departures`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Departures {
    pub stop: String,
    /// in the kiosk's time zone, like `2026-12-06T16:30`; the display counts its time
    /// steps from here
    pub from: String,
    /// the lines serving the stop, for switching them off on the kiosk; only in the
    /// layout of the coming departures
    #[serde(default)]
    pub lines: Vec<StopLine>,
    pub departures: Vec<Departure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopLine {
    /// as in [`Departure::line`]
    pub name: String,
    pub product: Product,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Departure {
    pub line: String,
    pub product: Product,
    pub direction: String,
    /// the planned time, like `16:08`
    pub time: String,
    /// in minutes; `None` without real-time data
    pub delay: Option<i32>,
    pub cancelled: bool,
    /// may be empty
    pub platform: String,
    /// there are remarks worth reading in the detail, like a disruption
    pub note: bool,
    pub detail: Detail,
}

/// the kind of vehicle, which also gives the line its colour
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Product {
    Suburban,
    Subway,
    Tram,
    Bus,
    Ferry,
    Regional,
    Express,
    /// from a newer server
    #[default]
    #[serde(other)]
    Other,
}

/// The forecast for one place, all values formatted with their units. Wind directions
/// are in degrees, where the wind comes from, like on a weather map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Weather {
    pub place: String,
    /// the official ones in force or announced, the most severe first
    pub warnings: Vec<WeatherWarning>,
    pub now: WeatherNow,
    /// from the current hour on
    pub hours: Vec<WeatherHour>,
    /// from today on
    pub days: Vec<WeatherDay>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeatherWarning {
    pub severity: WarningSeverity,
    pub title: String,
    /// when it applies, like "bis morgen, 07:00"
    pub time: String,
    pub detail: Detail,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarningSeverity {
    Moderate,
    Severe,
    Extreme,
    /// also for levels from a newer server
    #[default]
    #[serde(other)]
    Minor,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeatherNow {
    pub icon: WeatherIcon,
    pub condition: String,
    pub temperature: String,
    pub feels_like: String,
    pub wind: String,
    pub wind_direction: Option<u16>,
    pub gusts: String,
    pub humidity: String,
    pub pressure: String,
    pub cloud_cover: String,
    pub precipitation: String,
    /// today's, empty in polar day or night
    pub sunrise: String,
    pub sunset: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeatherHour {
    /// like `14:00`
    pub time: String,
    pub icon: WeatherIcon,
    pub temperature: String,
    /// empty when none is expected
    pub precipitation: String,
    pub probability: String,
    pub wind: String,
    pub wind_direction: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeatherDay {
    /// like "Heute" or "Mi. 9."
    pub label: String,
    pub today: bool,
    pub icon: WeatherIcon,
    pub condition: String,
    pub max: String,
    pub min: String,
    /// empty when none is expected
    pub precipitation: String,
    pub probability: String,
    pub wind: String,
    pub wind_direction: Option<u16>,
    pub sunrise: String,
    pub sunset: String,
    pub detail: Detail,
}

/// the pictures the display has for the weather
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeatherIcon {
    ClearDay,
    ClearNight,
    PartlyCloudyDay,
    PartlyCloudyNight,
    Overcast,
    Fog,
    Drizzle,
    Rain,
    Sleet,
    Snow,
    ShowersDay,
    ShowersNight,
    SnowShowersDay,
    SnowShowersNight,
    Thunderstorms,
    Hail,
    /// also for pictures from a newer server
    #[default]
    #[serde(other)]
    Unknown,
}
