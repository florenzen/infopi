// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The week's timetable of a class from WebUntis, through its JSON-RPC API.

use std::collections::HashMap;
use std::time::Duration;

use fluent_bundle::FluentArgs;
use infokiosk_protocol::{
    Detail, Layout, LessonState, Timetable, TimetableDay, TimetableLesson, TimetablePeriod,
    TimetableWeek,
};
use jiff::civil::{Date, Time, Weekday};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use reqwest::Url;
use reqwest::header::{CONTENT_TYPE, COOKIE};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tracing::warn;

use crate::http::HttpClient;
use crate::locale::Locale;
use crate::pane::{FetchError, Field, FieldKind, PaneType, Schedule, ViewContext};

const REFRESH: Duration = Duration::from_secs(15 * 60);
const STALE_AFTER: Duration = Duration::from_secs(60 * 60);
/// the display can page back this many weeks from the current one
const WEEKS_BEFORE: i64 = 1;
/// and forward this many
const WEEKS_AFTER: i64 = 2;

pub struct WebUntis;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// like `https://xyz.webuntis.com`
    pub server: String,
    pub school: String,
    pub username: String,
    /// a class name like "8m3"; without it, the class of the login
    pub class: Option<String>,
}

// no Debug, it would print the password
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Secrets {
    pub password: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Data {
    /// the periods of a school day
    pub periods: Vec<Period>,
    pub holidays: Vec<Holiday>,
    pub lessons: Vec<Lesson>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Period {
    pub name: String,
    pub start: Time,
    pub end: Time,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holiday {
    pub name: String,
    pub first: Date,
    pub last: Date,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lesson {
    pub date: Date,
    pub start: Time,
    pub end: Time,
    pub subjects: Vec<Name>,
    pub rooms: Vec<Room>,
    pub classes: Vec<String>,
    /// empty when the web app's endpoint failed, or in data cached before
    #[serde(default)]
    pub teachers: Vec<Teacher>,
    pub state: LessonState,
    /// substitution text, lesson text and notes, in that order
    pub texts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Teacher {
    /// an abbreviation, WebUntis shows students no full names
    pub short: String,
    /// the planned teacher, when this one substitutes
    pub original: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Name {
    pub short: String,
    pub long: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Room {
    pub short: String,
    pub long: String,
    /// the planned room, when it was changed
    pub original: Option<String>,
}

impl PaneType for WebUntis {
    const ID: &'static str = "webuntis";
    const NAME: &'static str = "pane-webuntis";
    const FIELDS: &'static [Field] = &[
        Field {
            key: "server",
            label: "webuntis-server",
            kind: FieldKind::Url,
            required: true,
        },
        Field {
            key: "school",
            label: "webuntis-school",
            kind: FieldKind::Text,
            required: true,
        },
        Field {
            key: "username",
            label: "webuntis-username",
            kind: FieldKind::Text,
            required: true,
        },
        Field {
            key: "password",
            label: "webuntis-password",
            kind: FieldKind::Secret,
            required: true,
        },
        Field {
            key: "class",
            label: "webuntis-class",
            kind: FieldKind::Text,
            required: false,
        },
    ];

    type Settings = Settings;
    type Secrets = Secrets;
    type Data = Data;

    fn schedule(_: &Settings) -> Schedule {
        Schedule {
            refresh: Some(REFRESH),
            stale_after: Some(STALE_AFTER),
        }
    }

    async fn fetch(
        settings: &Settings,
        secrets: &Secrets,
        client: &HttpClient,
    ) -> Result<Data, FetchError> {
        let password = secrets
            .password
            .as_deref()
            .ok_or(FetchError::MissingSecret("password"))?;
        let mut url = Url::parse(&settings.server)
            .and_then(|server| server.join("/WebUntis/jsonrpc.do"))
            .map_err(|e| FetchError::InvalidData(e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("school", &settings.school);
        let mut session = Session {
            client,
            url,
            cookie: None,
        };
        let login: Login = session
            .call(
                "authenticate",
                json!({
                    "user": settings.username,
                    "password": password,
                    "client": "infokiosk",
                }),
            )
            .await?;
        session.cookie = Some(format!("JSESSIONID={}", login.session_id));
        let data = session.data(settings, &login).await;
        // a failed logout does not matter, the session expires on the server
        let _ = session.call::<Value>("logout", json!({})).await;
        data
    }

    fn view(_: &Settings, data: &Data, ctx: &ViewContext) -> Layout {
        Layout::Timetable(timetable(data, ctx))
    }
}

struct Session<'a> {
    client: &'a HttpClient,
    url: Url,
    cookie: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Login {
    session_id: String,
    klasse_id: Option<u64>,
}

#[derive(Deserialize)]
struct Reply<T> {
    result: Option<T>,
    error: Option<RpcError>,
}

#[derive(Deserialize)]
struct RpcError {
    code: i64,
    message: String,
}

impl Session<'_> {
    async fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
    ) -> Result<T, FetchError> {
        let body = json!({"id": "1", "jsonrpc": "2.0", "method": method, "params": params});
        let mut request = self
            .client
            .post(self.url.clone())
            .await
            .header(CONTENT_TYPE, "application/json")
            .body(body.to_string());
        if let Some(cookie) = &self.cookie {
            request = request.header(COOKIE, cookie);
        }
        let bytes = request.send().await?.error_for_status()?.bytes().await?;
        let reply: Reply<T> = serde_json::from_slice(&bytes)
            .map_err(|e| FetchError::InvalidData(format!("{method}: {e}")))?;
        match reply {
            Reply {
                error: Some(error), ..
            } => Err(FetchError::Refused(format!(
                "{method}: {} ({})",
                error.message, error.code
            ))),
            Reply {
                result: Some(result),
                ..
            } => Ok(result),
            Reply { result: None, .. } => {
                Err(FetchError::InvalidData(format!("{method}: no result")))
            }
        }
    }

    async fn data(&self, settings: &Settings, login: &Login) -> Result<Data, FetchError> {
        let class = match &settings.class {
            Some(name) => {
                let classes: Vec<Class> = self.call("getKlassen", json!({})).await?;
                classes
                    .into_iter()
                    .find(|class| class.name.eq_ignore_ascii_case(name.trim()))
                    .map(|class| class.id)
                    .ok_or_else(|| FetchError::Refused(format!("no class {name:?}")))?
            }
            None => login
                .klasse_id
                .filter(|&id| id != 0)
                .ok_or_else(|| FetchError::Refused("the login has no class".into()))?,
        };
        // Today in UTC is a day off near midnight, and on weekends the current week is
        // the next one; a day more on each side and a week more at the end cover both.
        let monday = monday_of(Timestamp::now().to_zoned_datetime(TimeZone::UTC).date());
        let days = |n: i64| {
            monday
                .checked_add(n.days())
                .map_err(|e| FetchError::InvalidData(e.to_string()))
        };
        let first = days(-7 * WEEKS_BEFORE - 1)?;
        let last = days(7 * (WEEKS_AFTER + 2))?;

        let grid: Vec<GridDay> = self.call("getTimegridUnits", json!({})).await?;
        let holidays: Vec<RawHoliday> = self.call("getHolidays", json!({})).await?;
        let field_names = ["id", "name", "longname"];
        let lessons: Vec<RawLesson> = self
            .call(
                "getTimetable",
                json!({"options": {
                    "element": {"id": class, "type": 1},
                    "startDate": untis_date(first),
                    "endDate": untis_date(last),
                    "showInfo": true,
                    "showSubstText": true,
                    "showLsText": true,
                    "klasseFields": field_names,
                    "subjectFields": field_names,
                    "roomFields": field_names,
                }}),
            )
            .await?;
        let mondays = (-WEEKS_BEFORE..=WEEKS_AFTER + 1).filter_map(|week| days(7 * week).ok());
        let teachers = self.teachers(class, mondays).await;
        convert(grid, holidays, lessons, &teachers, first, last)
    }

    /// Teachers are not in the JSON-RPC timetable for students, but the web app's own
    /// weekly view has their abbreviations. It is not a documented API, so a failure only
    /// leaves the teachers out.
    async fn teachers(
        &self,
        class: u64,
        mondays: impl Iterator<Item = Date>,
    ) -> HashMap<u64, Vec<Teacher>> {
        let mut teachers = HashMap::new();
        for monday in mondays {
            match self.weekly(class, monday).await {
                Ok(week) => week.add_teachers(class, &mut teachers),
                Err(error) => {
                    warn!(%error, "no teachers from the WebUntis weekly view");
                    break;
                }
            }
        }
        teachers
    }

    async fn weekly(&self, class: u64, monday: Date) -> Result<WeeklyTable, FetchError> {
        let mut url = self
            .url
            .join("/WebUntis/api/public/timetable/weekly/data")
            .map_err(|e| FetchError::InvalidData(e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("elementType", "1")
            .append_pair("elementId", &class.to_string())
            .append_pair("date", &monday.to_string())
            .append_pair("formatId", "1");
        let mut request = self.client.get(url).await;
        if let Some(cookie) = &self.cookie {
            request = request.header(COOKIE, cookie);
        }
        let bytes = request.send().await?.error_for_status()?.bytes().await?;
        let weekly: Weekly = serde_json::from_slice(&bytes)
            .map_err(|e| FetchError::InvalidData(format!("weekly view: {e}")))?;
        Ok(weekly.data.result.data)
    }
}

#[derive(Deserialize)]
struct Weekly {
    data: WeeklyData,
}

#[derive(Deserialize)]
struct WeeklyData {
    result: WeeklyResult,
}

#[derive(Deserialize)]
struct WeeklyResult {
    data: WeeklyTable,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WeeklyTable {
    elements: Vec<WeeklyElement>,
    element_periods: HashMap<String, Vec<WeeklyPeriod>>,
}

#[derive(Deserialize)]
struct WeeklyElement {
    #[serde(rename = "type")]
    kind: u8,
    id: u64,
    name: String,
}

#[derive(Deserialize)]
struct WeeklyPeriod {
    id: u64,
    elements: Vec<PeriodElement>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PeriodElement {
    #[serde(rename = "type")]
    kind: u8,
    id: u64,
    /// 0 unless substituted
    #[serde(default)]
    org_id: u64,
}

const TEACHER: u8 = 2;

impl WeeklyTable {
    /// by lesson ID, which is the same as in the JSON-RPC timetable
    fn add_teachers(&self, class: u64, teachers: &mut HashMap<u64, Vec<Teacher>>) {
        let name = |id: u64| {
            self.elements
                .iter()
                .find(|e| e.kind == TEACHER && e.id == id)
                .map(|e| e.name.clone())
        };
        for period in self
            .element_periods
            .get(&class.to_string())
            .into_iter()
            .flatten()
        {
            let found: Vec<Teacher> = period
                .elements
                .iter()
                .filter(|e| e.kind == TEACHER)
                .filter_map(|e| {
                    Some(Teacher {
                        short: name(e.id)?,
                        original: (e.org_id != 0).then(|| name(e.org_id)).flatten(),
                    })
                })
                .collect();
            teachers.insert(period.id, found);
        }
    }
}

#[derive(Deserialize)]
struct Class {
    id: u64,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GridDay {
    /// 1 is Sunday
    day: u8,
    time_units: Vec<GridUnit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GridUnit {
    name: String,
    start_time: u32,
    end_time: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHoliday {
    long_name: String,
    start_date: u32,
    end_date: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLesson {
    id: u64,
    date: u32,
    start_time: u32,
    end_time: u32,
    #[serde(default)]
    kl: Vec<RawElement>,
    #[serde(default)]
    su: Vec<RawElement>,
    #[serde(default)]
    ro: Vec<RawElement>,
    code: Option<String>,
    subst_text: Option<String>,
    lstext: Option<String>,
    info: Option<String>,
}

#[derive(Deserialize)]
struct RawElement {
    #[serde(default)]
    name: String,
    #[serde(default)]
    longname: String,
    orgname: Option<String>,
}

fn untis_date(date: Date) -> u32 {
    let (year, month, day) = (date.year(), date.month(), date.day());
    u32::try_from(year).unwrap_or(0) * 10_000 + u32::from(month as u8) * 100 + u32::from(day as u8)
}

fn date(value: u32) -> Result<Date, FetchError> {
    let invalid = || FetchError::InvalidData(format!("date {value}"));
    let year = i16::try_from(value / 10_000).map_err(|_| invalid())?;
    Date::new(year, (value / 100 % 100) as i8, (value % 100) as i8).map_err(|_| invalid())
}

fn time(value: u32) -> Result<Time, FetchError> {
    Time::new((value / 100) as i8, (value % 100) as i8, 0, 0)
        .map_err(|_| FetchError::InvalidData(format!("time {value}")))
}

fn monday_of(date: Date) -> Date {
    let back = i64::from(date.weekday().to_monday_zero_offset());
    date.checked_sub(back.days()).unwrap_or(date)
}

fn convert(
    grid: Vec<GridDay>,
    holidays: Vec<RawHoliday>,
    lessons: Vec<RawLesson>,
    teachers: &HashMap<u64, Vec<Teacher>>,
    first: Date,
    last: Date,
) -> Result<Data, FetchError> {
    // the grid of Monday, schools rarely have different ones per day
    let units = grid
        .into_iter()
        .min_by_key(|day| (day.day + 5) % 7)
        .map(|day| day.time_units)
        .unwrap_or_default();
    let periods = units
        .into_iter()
        .map(|unit| {
            Ok(Period {
                name: unit.name,
                start: time(unit.start_time)?,
                end: time(unit.end_time)?,
            })
        })
        .collect::<Result<_, FetchError>>()?;

    let mut kept = Vec::new();
    for holiday in holidays {
        let holiday = Holiday {
            name: holiday.long_name,
            first: date(holiday.start_date)?,
            last: date(holiday.end_date)?,
        };
        if holiday.last >= first && holiday.first <= last {
            kept.push(holiday);
        }
    }

    let lessons = lessons
        .into_iter()
        .map(|raw| {
            let rooms: Vec<Room> = raw
                .ro
                .into_iter()
                .map(|room| Room {
                    short: room.name,
                    long: room.longname,
                    original: room.orgname,
                })
                .collect();
            let teachers = teachers.get(&raw.id).cloned().unwrap_or_default();
            let moved = rooms.iter().any(|room| room.original.is_some());
            let substituted = teachers.iter().any(|teacher| teacher.original.is_some());
            let state = match raw.code.as_deref() {
                Some("cancelled") => LessonState::Cancelled,
                Some("irregular") => LessonState::Changed,
                _ if moved || substituted => LessonState::Changed,
                _ => LessonState::Regular,
            };
            let mut texts: Vec<String> = Vec::new();
            for text in [raw.subst_text, raw.lstext, raw.info].into_iter().flatten() {
                let text = text.trim().to_owned();
                if !text.is_empty() && !texts.contains(&text) {
                    texts.push(text);
                }
            }
            Ok(Lesson {
                date: date(raw.date)?,
                start: time(raw.start_time)?,
                end: time(raw.end_time)?,
                subjects: raw
                    .su
                    .into_iter()
                    .map(|subject| Name {
                        short: subject.name,
                        long: subject.longname,
                    })
                    .collect(),
                rooms,
                classes: raw.kl.into_iter().map(|class| class.name).collect(),
                teachers,
                state,
                texts,
            })
        })
        .collect::<Result<_, FetchError>>()?;

    Ok(Data {
        periods,
        holidays: kept,
        lessons,
    })
}

/// a lesson placed on the grid, possibly several periods merged into one
struct Block<'a> {
    lesson: &'a Lesson,
    day: usize,
    first: usize,
    last: usize,
    end: Time,
    lane: usize,
    lanes: usize,
}

/// The current week, from Saturday on the next one, with the weeks around it.
fn timetable(data: &Data, ctx: &ViewContext) -> Timetable {
    let today = ctx
        .now
        .to_zoned_datetime(ctx.locale.time_zone.clone())
        .date();
    let current = match today.weekday() {
        Weekday::Saturday | Weekday::Sunday => today.checked_add(2.days()).map(monday_of),
        _ => Ok(monday_of(today)),
    }
    .unwrap_or(today);
    let weeks = (-WEEKS_BEFORE..=WEEKS_AFTER)
        .filter_map(|n| current.checked_add((7 * n).days()).ok())
        .map(|monday| week(data, monday, today, &ctx.locale))
        .collect();
    Timetable {
        weeks,
        current: u32::try_from(WEEKS_BEFORE).unwrap_or(0),
    }
}

fn week(data: &Data, monday: Date, today: Date, locale: &Locale) -> TimetableWeek {
    let day_index = |date: Date| -> Option<usize> {
        let days = monday.until(date).ok()?.get_days();
        usize::try_from(days).ok().filter(|&days| days < 7)
    };

    let mut blocks: Vec<Block> = Vec::new();
    let mut lessons: Vec<&Lesson> = data
        .lessons
        .iter()
        .filter(|lesson| day_index(lesson.date).is_some())
        .collect();
    lessons.sort_by_key(|lesson| (lesson.date, lesson.start));
    for lesson in lessons {
        let Some((first, last)) = rows(&data.periods, lesson) else {
            continue;
        };
        let day = day_index(lesson.date).unwrap_or_default();
        let continued = blocks.iter_mut().find(|block| {
            block.day == day && block.last + 1 == first && same_lesson(block.lesson, lesson)
        });
        match continued {
            Some(block) => {
                block.last = last;
                block.end = lesson.end;
            }
            None => blocks.push(Block {
                lesson,
                day,
                first,
                last,
                end: lesson.end,
                lane: 0,
                lanes: 1,
            }),
        }
    }
    assign_lanes(&mut blocks);

    // Saturday only when there are lessons
    let day_count = if blocks.iter().any(|block| block.day == 5) {
        6
    } else {
        5
    };
    let days = (0..day_count)
        .map(|i| {
            let date = monday.checked_add(i64::from(i).days()).unwrap_or(monday);
            TimetableDay {
                label: locale.calendar_date(date),
                today: date == today,
                note: data
                    .holidays
                    .iter()
                    .find(|holiday| holiday.first <= date && date <= holiday.last)
                    .map(|holiday| holiday.name.clone()),
            }
        })
        .collect();

    // only the periods in use this week, a whole day's grid when there are none
    let first_row = blocks.iter().map(|block| block.first).min().unwrap_or(0);
    let last_row = blocks
        .iter()
        .map(|block| block.last)
        .max()
        .unwrap_or(data.periods.len().saturating_sub(1));
    let periods = data
        .periods
        .iter()
        .enumerate()
        .filter(|(i, _)| (first_row..=last_row).contains(i))
        .map(|(_, period)| TimetablePeriod {
            label: period.name.clone(),
            time: Locale::clock_time(period.start),
        })
        .collect();

    let lessons = blocks
        .iter()
        .map(|block| {
            let index = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
            TimetableLesson {
                day: index(block.day),
                period: index(block.first - first_row),
                span: index(block.last - block.first + 1),
                lane: index(block.lane),
                lanes: index(block.lanes),
                subject: subject_label(block.lesson),
                teacher: block
                    .lesson
                    .teachers
                    .iter()
                    .map(|teacher| teacher.short.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                room: block
                    .lesson
                    .rooms
                    .iter()
                    .map(|room| room.short.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                state: block.lesson.state,
                note: !block.lesson.texts.is_empty(),
                detail: detail(block, &data.periods, locale),
            }
        })
        .collect();

    TimetableWeek {
        days,
        periods,
        lessons,
    }
}

/// the first and last period the lesson overlaps
fn rows(periods: &[Period], lesson: &Lesson) -> Option<(usize, usize)> {
    let overlaps = |period: &Period| period.start < lesson.end && lesson.start < period.end;
    let first = periods.iter().position(overlaps)?;
    let last = periods.iter().rposition(overlaps)?;
    Some((first, last))
}

/// whether `next` continues `lesson` as a double period
fn same_lesson(lesson: &Lesson, next: &Lesson) -> bool {
    lesson.subjects == next.subjects
        && lesson.rooms == next.rooms
        && lesson.classes == next.classes
        && lesson.state == next.state
        && lesson.texts == next.texts
}

/// Side by side like in Untis: overlapping lessons get one lane each, and all lessons
/// of a group that overlaps share the same number of lanes.
fn assign_lanes(blocks: &mut [Block]) {
    blocks.sort_by(|a, b| {
        (a.day, a.first, subject_label(a.lesson)).cmp(&(b.day, b.first, subject_label(b.lesson)))
    });
    let mut start = 0;
    while start < blocks.len() {
        let mut end = start;
        let mut group_last = blocks[start].last;
        // the last row each lane is taken up to
        let mut lanes: Vec<usize> = Vec::new();
        while end < blocks.len()
            && blocks[end].day == blocks[start].day
            && blocks[end].first <= group_last
        {
            let block = &mut blocks[end];
            match lanes.iter().position(|&taken| taken < block.first) {
                Some(lane) => {
                    lanes[lane] = block.last;
                    block.lane = lane;
                }
                None => {
                    block.lane = lanes.len();
                    lanes.push(block.last);
                }
            }
            group_last = group_last.max(block.last);
            end += 1;
        }
        for block in &mut blocks[start..end] {
            block.lanes = lanes.len();
        }
        start = end;
    }
}

fn subject_label(lesson: &Lesson) -> String {
    if lesson.subjects.is_empty() {
        return "–".to_owned();
    }
    lesson
        .subjects
        .iter()
        .map(|subject| subject.short.as_str())
        .collect::<Vec<_>>()
        .join("/")
}

fn detail(block: &Block, periods: &[Period], locale: &Locale) -> Detail {
    let lesson = block.lesson;
    let title = if lesson.subjects.is_empty() {
        locale.text("webuntis-lesson", None)
    } else {
        lesson
            .subjects
            .iter()
            .map(|subject| {
                if subject.long.is_empty() {
                    subject.short.clone()
                } else {
                    subject.long.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" / ")
    };

    let mut lines = Vec::new();
    let period_name = |row: usize| periods[row].name.clone();
    let mut args = FluentArgs::new();
    args.set("first", period_name(block.first));
    args.set("last", period_name(block.last));
    let period_text = if block.first == block.last {
        locale.text("webuntis-period", Some(&args))
    } else {
        locale.text("webuntis-periods", Some(&args))
    };
    lines.push(format!(
        "{}, {} ({}–{})",
        locale.calendar_date(lesson.date),
        period_text,
        Locale::clock_time(lesson.start),
        Locale::clock_time(block.end),
    ));

    for room in &lesson.rooms {
        let name = if room.long.is_empty() || room.long == room.short {
            room.short.clone()
        } else {
            format!("{} ({})", room.short, room.long)
        };
        let mut args = FluentArgs::new();
        args.set("room", name);
        lines.push(match &room.original {
            Some(original) => {
                args.set("original", original.clone());
                locale.text("webuntis-room-changed", Some(&args))
            }
            None => locale.text("webuntis-room", Some(&args)),
        });
    }
    for teacher in &lesson.teachers {
        let mut args = FluentArgs::new();
        args.set("teacher", teacher.short.clone());
        lines.push(match &teacher.original {
            Some(original) => {
                args.set("original", original.clone());
                locale.text("webuntis-teacher-changed", Some(&args))
            }
            None => locale.text("webuntis-teacher", Some(&args)),
        });
    }
    if lesson.classes.len() > 1 {
        lines.push(locale.text_with("webuntis-classes", "classes", lesson.classes.join(", ")));
    }
    match lesson.state {
        LessonState::Cancelled => lines.push(locale.text("webuntis-cancelled", None)),
        LessonState::Changed => lines.push(locale.text("webuntis-changed", None)),
        LessonState::Regular => {}
    }
    for text in &lesson.texts {
        lines.extend(
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned),
        );
    }
    Detail { title, lines }
}
