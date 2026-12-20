// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The events of an iCalendar file (RFC 5545) and their occurrences in a date range.
//!
//! Recurrences are expanded in the wall-clock time of the event's own time zone, with
//! that time standing in as UTC for the `rrule` crate. jiff then places each occurrence
//! in the real zone, so a weekly 18:00 event stays at 18:00 across daylight saving.

use std::collections::HashSet;

use chrono::{NaiveDate, TimeZone as _};
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

/// longer descriptions are cut, the detail overlay has no room for more
const MAX_DESCRIPTION: usize = 1500;
/// occurrences of one repeating event in one range, against runaway rules
const MAX_OCCURRENCES: u16 = 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub uid: String,
    pub title: String,
    pub location: String,
    pub description: String,
    pub start: When,
    pub end: Option<When>,
    /// ISO 8601, like `PT1H30M`, when there is no end
    pub duration: Option<String>,
    pub rrule: Option<String>,
    pub rdates: Vec<When>,
    pub exdates: Vec<When>,
    /// set on a changed occurrence of a repeating event
    pub recurrence_id: Option<When>,
    pub cancelled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum When {
    Date {
        date: Date,
    },
    /// without a zone: floating, the same wall-clock time everywhere
    Local {
        at: DateTime,
        zone: Option<String>,
    },
    Utc {
        at: Timestamp,
    },
}

/// one occurrence, in InfoPi's time zone
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence<'a> {
    pub event: &'a Event,
    pub span: Placed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placed {
    /// the end is exclusive
    AllDay {
        start: Date,
        end: Date,
    },
    Timed {
        start: DateTime,
        end: DateTime,
    },
}

pub fn parse(text: &str) -> Result<Vec<Event>, String> {
    let mut lines = unfold(text)
        .into_iter()
        .filter_map(|line| parse_line(&line));
    match lines.next() {
        Some(first) if first.name == "BEGIN" && first.value.eq_ignore_ascii_case("VCALENDAR") => {}
        _ => return Err("not an iCalendar file".into()),
    }
    let mut events = Vec::new();
    // components inside a VEVENT, like VALARM, are skipped with their properties
    let mut stack: Vec<String> = Vec::new();
    let mut current: Option<Vec<Property>> = None;
    for property in lines {
        match property.name.as_str() {
            "BEGIN" => {
                let name = property.value.to_ascii_uppercase();
                if stack.is_empty() && name == "VEVENT" {
                    current = Some(Vec::new());
                }
                stack.push(name);
            }
            "END" => {
                if stack.pop().as_deref() == Some("VEVENT")
                    && stack.is_empty()
                    && let Some(properties) = current.take()
                    && let Some(event) = event(&properties)
                {
                    events.push(event);
                }
            }
            _ if stack.len() == 1 => {
                if let Some(properties) = &mut current {
                    properties.push(property);
                }
            }
            _ => {}
        }
    }
    Ok(events)
}

struct Property {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Property {
    fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => lines.push(line.to_owned()),
        }
    }
    lines
}

/// `NAME;PARAM=value;PARAM="quoted:value":VALUE`
fn parse_line(line: &str) -> Option<Property> {
    let mut quoted = false;
    let colon = line.char_indices().find_map(|(i, c)| {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => return Some(i),
            _ => {}
        }
        None
    })?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.trim().to_ascii_uppercase();
    let params = parts
        .filter_map(|part| {
            let (key, value) = part.split_once('=')?;
            Some((key.to_ascii_uppercase(), value.trim_matches('"').to_owned()))
        })
        .collect();
    Some(Property {
        name,
        params,
        value: value.to_owned(),
    })
}

fn event(properties: &[Property]) -> Option<Event> {
    let get = |name: &str| properties.iter().find(|p| p.name == name);
    let text = |name: &str| get(name).map(|p| unescape(&p.value)).unwrap_or_default();
    let all = |name: &'static str| -> Vec<When> {
        properties
            .iter()
            .filter(|p| p.name == name)
            .flat_map(|p| p.value.split(',').filter_map(|v| when(p, v)))
            .collect()
    };
    let start = get("DTSTART").and_then(|p| when(p, &p.value))?;
    let mut description = text("DESCRIPTION").trim().to_owned();
    if let Some((cut, _)) = description.char_indices().nth(MAX_DESCRIPTION) {
        description.truncate(cut);
        description.push('…');
    }
    Some(Event {
        uid: text("UID"),
        title: text("SUMMARY").trim().to_owned(),
        location: text("LOCATION").trim().to_owned(),
        description,
        start,
        end: get("DTEND").and_then(|p| when(p, &p.value)),
        duration: get("DURATION").map(|p| p.value.trim().to_owned()),
        rrule: get("RRULE").map(|p| p.value.trim().to_owned()),
        rdates: all("RDATE"),
        exdates: all("EXDATE"),
        recurrence_id: get("RECURRENCE-ID").and_then(|p| when(p, &p.value)),
        cancelled: get("STATUS").is_some_and(|p| p.value.eq_ignore_ascii_case("CANCELLED")),
    })
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn when(property: &Property, value: &str) -> Option<When> {
    let value = value.trim();
    if property.param("VALUE") == Some("PERIOD") {
        return None;
    }
    if property.param("VALUE") == Some("DATE") || value.len() == 8 {
        return Some(When::Date {
            date: Date::strptime("%Y%m%d", value).ok()?,
        });
    }
    if let Some(utc) = value.strip_suffix('Z') {
        let at = DateTime::strptime("%Y%m%dT%H%M%S", utc).ok()?;
        return Some(When::Utc {
            at: at.to_zoned_datetime(TimeZone::UTC).ok()?.timestamp(),
        });
    }
    Some(When::Local {
        at: DateTime::strptime("%Y%m%dT%H%M%S", value).ok()?,
        zone: property.param("TZID").map(str::to_owned),
    })
}

/// Unknown names, like Windows ones, fall back to InfoPi's zone. Some writers put a
/// path before the IANA name, like `/mozilla.org/20050126_1/Europe/Berlin`.
fn zone(name: &str, infopi: &TimeZone) -> TimeZone {
    if let Ok(zone) = TimeZone::get(name) {
        return zone;
    }
    let parts: Vec<&str> = name.rsplitn(3, '/').collect();
    if let [city, area, _] = parts.as_slice()
        && let Ok(zone) = TimeZone::get(&format!("{area}/{city}"))
    {
        return zone;
    }
    infopi.clone()
}

impl When {
    /// the wall-clock time in `zone`; dates start at midnight
    fn wall(&self, zone: &TimeZone, infopi: &TimeZone) -> Option<DateTime> {
        Some(match self {
            Self::Date { date } => date.to_datetime(jiff::civil::Time::midnight()),
            Self::Local { at, zone: None } => *at,
            Self::Local {
                at,
                zone: Some(name),
            } => {
                let own = self::zone(name, infopi);
                if own == *zone {
                    *at
                } else {
                    at.to_zoned_datetime(own)
                        .ok()?
                        .with_time_zone(zone.clone())
                        .datetime()
                }
            }
            Self::Utc { at } => at.to_zoned_datetime(zone.clone()).datetime(),
        })
    }
}

/// The occurrences that overlap the days `from` until before `to`. Changed occurrences
/// replace the ones they were moved from; cancelled ones are left out.
pub fn occurrences<'a>(
    events: &'a [Event],
    from: Date,
    to: Date,
    infopi: &TimeZone,
) -> Vec<Occurrence<'a>> {
    let moved: HashSet<(&str, DateTime)> = events
        .iter()
        .filter_map(|event| {
            let master = events
                .iter()
                .find(|m| m.uid == event.uid && m.recurrence_id.is_none())?;
            let id = event.recurrence_id.as_ref()?;
            Some((event.uid.as_str(), id.wall(&master.zone(infopi), infopi)?))
        })
        .collect();
    let mut found = Vec::new();
    for event in events.iter().filter(|e| !e.cancelled) {
        let zone = event.zone(infopi);
        let Some(start) = event.start.wall(&zone, infopi) else {
            continue;
        };
        let starts = if event.recurrence_id.is_some() {
            vec![start]
        } else {
            event.starts(start, &zone, from, to, infopi)
        };
        for wall in starts {
            if event.recurrence_id.is_none() && moved.contains(&(event.uid.as_str(), wall)) {
                continue;
            }
            if let Some(span) = event.place(wall, &zone, infopi)
                && span.overlaps(from, to)
            {
                found.push(Occurrence { event, span });
            }
        }
    }
    found.sort_by(|a, b| (a.span.order(), &a.event.title).cmp(&(b.span.order(), &b.event.title)));
    found
}

impl Event {
    fn all_day(&self) -> bool {
        matches!(self.start, When::Date { .. })
    }

    /// where the wall-clock times are; UTC times are shown in InfoPi's zone
    fn zone(&self, infopi: &TimeZone) -> TimeZone {
        match &self.start {
            When::Local {
                zone: Some(name), ..
            } => zone(name, infopi),
            _ => infopi.clone(),
        }
    }

    /// Wall-clock starts around the range. Without a usable rule, only the first one;
    /// a broken rule should not hide the event.
    fn starts(
        &self,
        start: DateTime,
        zone: &TimeZone,
        from: Date,
        to: Date,
        infopi: &TimeZone,
    ) -> Vec<DateTime> {
        let Some(rule) = &self.rrule else {
            let mut starts = vec![start];
            starts.extend(self.rdates.iter().filter_map(|d| d.wall(zone, infopi)));
            return starts;
        };
        let fake = |at: DateTime| {
            let date = NaiveDate::from_ymd_opt(
                i32::from(at.year()),
                u32::try_from(at.month()).ok()?,
                u32::try_from(at.day()).ok()?,
            )?;
            let naive = date.and_hms_opt(
                u32::try_from(at.hour()).ok()?,
                u32::try_from(at.minute()).ok()?,
                u32::try_from(at.second()).ok()?,
            )?;
            rrule::Tz::UTC.from_local_datetime(&naive).single()
        };
        let unfake = |at: chrono::DateTime<rrule::Tz>| {
            let naive = at.naive_local();
            DateTime::strptime("%Y%m%dT%H%M%S", naive.format("%Y%m%dT%H%M%S").to_string()).ok()
        };
        let parsed = Self::until_as_wall(rule, zone).parse::<rrule::RRule<rrule::Unvalidated>>();
        let Some(set) = fake(start).and_then(|dtstart| parsed.ok()?.build(dtstart).ok()) else {
            return vec![start];
        };
        // a day of slack on each side: the range is in InfoPi's zone, the rule in the event's
        let longest = self.length_days().max(1) + 1;
        let window_start = from.checked_sub(longest.days()).unwrap_or(from);
        let window_end = to.checked_add(1.day()).unwrap_or(to);
        let midnight = |d: Date| fake(d.to_datetime(jiff::civil::Time::midnight()));
        let (Some(after), Some(before)) = (midnight(window_start), midnight(window_end)) else {
            return vec![start];
        };
        let mut set = set.after(after).before(before);
        for date in self
            .rdates
            .iter()
            .filter_map(|d| fake(d.wall(zone, infopi)?))
        {
            set = set.rdate(date);
        }
        for date in self
            .exdates
            .iter()
            .filter_map(|d| fake(d.wall(zone, infopi)?))
        {
            set = set.exdate(date);
        }
        set.all(MAX_OCCURRENCES)
            .dates
            .into_iter()
            .filter_map(unfake)
            .collect()
    }

    /// UNTIL as a wall-clock time in fake UTC, like the rule's start
    fn until_as_wall(rule: &str, zone: &TimeZone) -> String {
        rule.split(';')
            .map(|part| {
                let Some(value) = part
                    .split_once('=')
                    .filter(|(key, _)| key.eq_ignore_ascii_case("UNTIL"))
                    .map(|(_, value)| value)
                else {
                    return part.to_owned();
                };
                let until = match value.strip_suffix('Z') {
                    Some(utc) => DateTime::strptime("%Y%m%dT%H%M%S", utc)
                        .ok()
                        .and_then(|at| at.to_zoned_datetime(TimeZone::UTC).ok())
                        .map(|at| at.with_time_zone(zone.clone()).datetime()),
                    None if value.len() == 8 => Date::strptime("%Y%m%d", value)
                        .ok()
                        .map(|date| date.to_datetime(jiff::civil::Time::constant(23, 59, 59, 0))),
                    None => DateTime::strptime("%Y%m%dT%H%M%S", value).ok(),
                };
                match until {
                    Some(at) => format!("UNTIL={}Z", at.strftime("%Y%m%dT%H%M%S")),
                    None => part.to_owned(),
                }
            })
            .collect::<Vec<_>>()
            .join(";")
    }

    fn length_days(&self) -> i64 {
        match (&self.start, &self.end) {
            (When::Date { date: start }, Some(When::Date { date: end })) => start
                .until(*end)
                .map_or(1, |span| i64::from(span.get_days())),
            _ => 1,
        }
    }

    fn place(&self, wall: DateTime, zone: &TimeZone, infopi: &TimeZone) -> Option<Placed> {
        if self.all_day() {
            let start = wall.date();
            let days = match (&self.end, &self.duration) {
                (Some(_), _) => self.length_days().max(1),
                (None, Some(duration)) => duration
                    .parse::<Span>()
                    .ok()
                    .map_or(1, |span| {
                        i64::from(span.get_days()) + 7 * i64::from(span.get_weeks())
                    })
                    .max(1),
                (None, None) => 1,
            };
            return Some(Placed::AllDay {
                start,
                end: start.checked_add(days.days()).ok()?,
            });
        }
        let first = self
            .start
            .wall(zone, infopi)?
            .to_zoned_datetime(zone.clone())
            .ok()?;
        let length = match (&self.end, &self.duration) {
            (Some(end), _) => {
                let end = end
                    .wall(zone, infopi)?
                    .to_zoned_datetime(zone.clone())
                    .ok()?;
                first.timestamp().duration_until(end.timestamp())
            }
            (None, Some(duration)) => {
                let span = duration.parse::<Span>().ok()?;
                span.to_duration(&first).ok()?
            }
            (None, None) => SignedDuration::ZERO,
        }
        .max(SignedDuration::ZERO);
        let start = wall.to_zoned_datetime(zone.clone()).ok()?.timestamp();
        let end = start.checked_add(length).ok()?;
        Some(Placed::Timed {
            start: start.to_zoned_datetime(infopi.clone()).datetime(),
            end: end.to_zoned_datetime(infopi.clone()).datetime(),
        })
    }
}

impl Placed {
    /// by day, all-day events first
    pub fn order(&self) -> (Date, bool, DateTime) {
        match *self {
            Self::AllDay { start, .. } => (
                start,
                false,
                start.to_datetime(jiff::civil::Time::midnight()),
            ),
            Self::Timed { start, .. } => (start.date(), true, start),
        }
    }

    fn overlaps(&self, from: Date, to: Date) -> bool {
        match *self {
            Self::AllDay { start, end } => start < to && end > from,
            Self::Timed { start, end } => {
                let (from, to) = (
                    from.to_datetime(jiff::civil::Time::midnight()),
                    to.to_datetime(jiff::civil::Time::midnight()),
                );
                start < to && (end > from || (end == start && start >= from))
            }
        }
    }
}
