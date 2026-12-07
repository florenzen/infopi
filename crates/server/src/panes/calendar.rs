// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! Calendars from iCalendar (ICS) feeds, for the display's day, week and month views.

mod ics;

use std::time::Duration;

use fluent_bundle::FluentArgs;
use infokiosk_protocol::{
    Calendar as CalendarView, CalendarColor, CalendarEvent, CalendarInfo, CalendarLabels, Detail,
    Layout,
};
use jiff::ToSpan;
use jiff::civil::{Date, DateTime};
use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::http::HttpClient;
use crate::locale::Locale;
use crate::pane::{FetchError, Field, FieldKind, PaneType, Schedule, ViewContext};

pub use ics::{Event, When};

const REFRESH: Duration = Duration::from_secs(15 * 60);
const STALE_AFTER: Duration = Duration::from_secs(2 * 60 * 60);
/// larger feeds are refused rather than read into memory
const MAX_FEED_BYTES: usize = 10 * 1024 * 1024;
/// the detail overlay shows this many description lines
const MAX_DESCRIPTION_LINES: usize = 12;

pub struct Calendar;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub calendars: Vec<Source>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub url: String,
    pub name: String,
    /// by position when not set
    pub color: Option<CalendarColor>,
    /// events with one of these in the title are left out, ignoring case
    #[serde(default)]
    pub hide: Vec<String>,
}

impl Source {
    fn hides(&self, title: &str) -> bool {
        let title = title.to_lowercase();
        self.hide
            .iter()
            .map(|word| word.trim().to_lowercase())
            .any(|word| !word.is_empty() && title.contains(&word))
    }
}

/// the events of each calendar, in the order of the settings
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Data {
    pub calendars: Vec<Vec<Event>>,
}

const COLORS: &[&str] = &[
    "blue", "green", "red", "orange", "purple", "teal", "pink", "yellow",
];

const SOURCE_FIELDS: &[Field] = &[
    Field {
        key: "name",
        label: "calendar-name",
        kind: FieldKind::Text,
        required: true,
    },
    Field {
        key: "url",
        label: "calendar-url",
        kind: FieldKind::Url,
        required: true,
    },
    Field {
        key: "color",
        label: "calendar-color",
        kind: FieldKind::Select(COLORS),
        required: false,
    },
    Field {
        key: "hide",
        label: "calendar-hide",
        kind: FieldKind::List,
        required: false,
    },
];

impl PaneType for Calendar {
    const ID: &'static str = "calendar";
    const NAME: &'static str = "pane-calendar";
    const FIELDS: &'static [Field] = &[Field {
        key: "calendars",
        label: "calendar-calendars",
        kind: FieldKind::Records(SOURCE_FIELDS),
        required: true,
    }];

    type Settings = Settings;
    type Secrets = crate::pane::Nothing;
    type Data = Data;

    fn schedule(_settings: &Settings) -> Schedule {
        Schedule {
            refresh: Some(REFRESH),
            stale_after: Some(STALE_AFTER),
        }
    }

    /// all calendars or none, so a failing feed shows up as stale data
    async fn fetch(
        settings: &Settings,
        _secrets: &Self::Secrets,
        client: &HttpClient,
    ) -> Result<Data, FetchError> {
        let mut calendars = Vec::new();
        for source in &settings.calendars {
            let url =
                Url::parse(&source.url).map_err(|e| FetchError::InvalidData(e.to_string()))?;
            let response = client.get(url).await.send().await?.error_for_status()?;
            let text = read_limited(response).await?;
            calendars.push(ics::parse(&text).map_err(FetchError::InvalidData)?);
        }
        Ok(Data { calendars })
    }

    /// from the month before the current one to the end of the second one after it
    fn view(settings: &Settings, data: &Data, ctx: &ViewContext) -> Layout {
        let today = ctx
            .now
            .to_zoned_datetime(ctx.locale.time_zone.clone())
            .date();
        let month = today.first_of_month();
        let from = month.checked_sub(1.month()).unwrap_or(month);
        let to = month.checked_add(3.months()).unwrap_or(month);
        Layout::Calendar(Box::new(calendar(settings, data, ctx, from, to)))
    }

    fn view_range(
        settings: &Settings,
        data: &Data,
        ctx: &ViewContext,
        from: Date,
        to: Date,
    ) -> Option<Layout> {
        Some(Layout::Calendar(Box::new(calendar(
            settings, data, ctx, from, to,
        ))))
    }
}

async fn read_limited(mut response: reqwest::Response) -> Result<String, FetchError> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_FEED_BYTES {
            return Err(FetchError::InvalidData(format!(
                "more than {MAX_FEED_BYTES} bytes"
            )));
        }
    }
    String::from_utf8(body).map_err(|e| FetchError::InvalidData(e.to_string()))
}

fn calendar(
    settings: &Settings,
    data: &Data,
    ctx: &ViewContext,
    from: Date,
    to: Date,
) -> CalendarView {
    let locale = &ctx.locale;
    let today = ctx.now.to_zoned_datetime(locale.time_zone.clone()).date();
    let mut events: Vec<(ics::Placed, CalendarEvent)> = settings
        .calendars
        .iter()
        .zip(&data.calendars)
        .enumerate()
        .flat_map(|(index, (source, events))| {
            ics::occurrences(events, from, to, &locale.time_zone)
                .into_iter()
                .filter(|o| !source.hides(&o.event.title))
                .map(move |o| (o.span, event(index, source, &o, locale)))
        })
        .collect();
    events.sort_by_key(|(span, event)| (span.order(), event.calendar));
    CalendarView {
        calendars: settings
            .calendars
            .iter()
            .enumerate()
            .map(|(i, source)| CalendarInfo {
                name: source.name.clone(),
                color: source
                    .color
                    .unwrap_or(CalendarColor::ALL[i % CalendarColor::ALL.len()]),
            })
            .collect(),
        from: from.to_string(),
        to: to.to_string(),
        today: today.to_string(),
        labels: CalendarLabels {
            weekdays: (1..=7)
                .map(|day| locale.text_with("weekday-short", "weekday", day))
                .collect(),
            months: (1..=12)
                .map(|month| locale.text_with("month-long", "month", month))
                .collect(),
        },
        events: events.into_iter().map(|(_, event)| event).collect(),
    }
}

fn event(
    index: usize,
    source: &Source,
    occurrence: &ics::Occurrence,
    locale: &Locale,
) -> CalendarEvent {
    let event = occurrence.event;
    let title = if event.title.is_empty() {
        locale.text("calendar-untitled", None)
    } else {
        event.title.clone()
    };
    let (all_day, start, end) = match occurrence.span {
        ics::Placed::AllDay { start, end } => (true, start.to_string(), end.to_string()),
        ics::Placed::Timed { start, end } => (false, minutes(start), minutes(end)),
    };
    let mut lines = vec![when(occurrence.span, locale)];
    if !event.location.is_empty() {
        lines.push(event.location.clone());
    }
    lines.push(locale.text_with("calendar-source", "name", source.name.clone()));
    let description: Vec<&str> = event
        .description
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if !description.is_empty() {
        lines.push(String::new());
        lines.extend(
            description
                .iter()
                .take(MAX_DESCRIPTION_LINES)
                .map(|&line| line.to_owned()),
        );
        if description.len() > MAX_DESCRIPTION_LINES {
            lines.push("…".to_owned());
        }
    }
    CalendarEvent {
        calendar: u32::try_from(index).unwrap_or(u32::MAX),
        title: title.clone(),
        all_day,
        start,
        end,
        detail: Detail { title, lines },
    }
}

/// `2026-12-05T18:30`, without seconds
fn minutes(at: DateTime) -> String {
    at.strftime("%Y-%m-%dT%H:%M").to_string()
}

/// "Sa., 5. Dezember, 18:00–19:30", or a range of days
fn when(span: ics::Placed, locale: &Locale) -> String {
    match span {
        ics::Placed::AllDay { start, end } => {
            let last = end.yesterday().unwrap_or(start).max(start);
            if last == start {
                locale.calendar_date(start)
            } else {
                range(locale.calendar_date(start), locale.calendar_date(last))
            }
        }
        ics::Placed::Timed { start, end } => {
            let from = Locale::clock_time(start.time());
            let until = Locale::clock_time(end.time());
            let mut args = FluentArgs::new();
            args.set("date", locale.calendar_date(start.date()));
            if start == end {
                args.set("time", from);
                locale.text("calendar-at", Some(&args))
            } else if start.date() == end.date() {
                args.set("time", format!("{from}–{until}"));
                locale.text("calendar-at", Some(&args))
            } else {
                args.set("time", from);
                let first = locale.text("calendar-at", Some(&args));
                let mut args = FluentArgs::new();
                args.set("date", locale.calendar_date(end.date()));
                args.set("time", until);
                range(first, locale.text("calendar-at", Some(&args)))
            }
        }
    }
}

fn range(first: String, last: String) -> String {
    format!("{first} – {last}")
}
