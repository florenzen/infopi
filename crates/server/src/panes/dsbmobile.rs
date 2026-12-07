// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! Substitution plans from DSBmobile, published there as Untis HTML pages, filtered by class.

use std::collections::BTreeMap;
use std::time::Duration;

use fluent_bundle::FluentArgs;
use infokiosk_protocol::{Detail, Layout, TextLine};
use jiff::civil::Date;
use reqwest::Url;
use scraper::{CaseSensitivity, ElementRef, Html, Selector};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::http::HttpClient;
use crate::locale::{Locale, Message};
use crate::pane::{FetchError, Field, FieldKind, PaneType, Schedule, ViewContext};

const API: &str = "https://mobileapi.dsbcontrol.de/";
const REFRESH: Duration = Duration::from_secs(15 * 60);
const STALE_AFTER: Duration = Duration::from_secs(60 * 60);
/// in the new columns: the lesson does not take place
const NONE: &str = "---";
/// as substitute: not decided yet
const OPEN: &str = "???";

pub struct DsbMobile;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub username: String,
    /// class headings of the plan like "5A", or sections like "dal"
    pub classes: Vec<String>,
    /// not a form field, tests point it at a mock server
    #[serde(skip)]
    pub api: Option<String>,
}

// no Debug, it would print the password
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Secrets {
    pub password: Option<String>,
}

/// the whole plan, so changing the classes needs no new fetch
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Data {
    pub days: Vec<Day>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Day {
    pub date: Date,
    pub entries: Vec<Entry>,
}

/// One row as Untis wrote it, `---` and `???` included. Columns the plan does not
/// have are empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// the heading it is listed under, like "5A" or "dal"
    pub group: String,
    pub period: String,
    pub teacher: String,
    pub subject: String,
    pub original_subject: String,
    pub room: String,
    pub original_room: String,
    pub text: String,
}

impl PaneType for DsbMobile {
    const ID: &'static str = "dsbmobile";
    const NAME: &'static str = "pane-dsbmobile";
    const FIELDS: &'static [Field] = &[
        Field {
            key: "username",
            label: "dsbmobile-username",
            kind: FieldKind::Text,
            required: true,
        },
        Field {
            key: "password",
            label: "dsbmobile-password",
            kind: FieldKind::Secret,
            required: true,
        },
        Field {
            key: "classes",
            label: "dsbmobile-classes",
            kind: FieldKind::List,
            required: true,
        },
    ];

    type Settings = Settings;
    type Secrets = Secrets;
    type Data = Data;

    fn validate(settings: &Settings) -> Vec<(String, Message)> {
        if settings.classes.iter().all(|class| class.trim().is_empty()) {
            vec![("classes".to_owned(), Message::new("config-required"))]
        } else {
            Vec::new()
        }
    }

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
        let api = Url::parse(settings.api.as_deref().unwrap_or(API))
            .map_err(|e| FetchError::InvalidData(e.to_string()))?;
        let endpoint = |name: &str| {
            api.join(name)
                .map_err(|e| FetchError::InvalidData(e.to_string()))
        };

        let mut login = endpoint("authid")?;
        // the Android app's values; the API refuses unknown apps
        login
            .query_pairs_mut()
            .append_pair("bundleid", "de.heinekingmedia.dsbmobile")
            .append_pair("appversion", "35")
            .append_pair("osversion", "22")
            .append_pair("pushid", "")
            .append_pair("user", &settings.username)
            .append_pair("password", password);
        let token: String = get_json(client, login).await?;
        // a wrong login is no HTTP error, only an empty token
        if token.is_empty() {
            return Err(FetchError::Refused("login refused".into()));
        }

        let mut list = endpoint("dsbtimetables")?;
        list.query_pairs_mut().append_pair("authid", &token);
        let plans: Vec<Item> = get_json(client, list).await?;
        let mut urls = Vec::new();
        for plan in &plans {
            plan.html_pages(&mut urls);
        }
        if urls.is_empty() && !plans.is_empty() {
            return Err(FetchError::InvalidData("no Untis HTML pages".into()));
        }

        let mut pages = Vec::new();
        for url in urls {
            let bytes = get(client, url).await?.bytes().await.map_err(without_url)?;
            pages.push(parse_page(&decode(&bytes)).map_err(FetchError::InvalidData)?);
        }
        merge(pages).map_err(FetchError::InvalidData)
    }

    fn view(settings: &Settings, data: &Data, ctx: &ViewContext) -> Layout {
        let locale = &ctx.locale;
        let today = ctx.now.to_zoned_datetime(locale.time_zone.clone()).date();
        let days: Vec<&Day> = data.days.iter().filter(|day| day.date >= today).collect();
        if days.is_empty() {
            return Layout::Text {
                lines: vec![TextLine {
                    text: locale.text("dsbmobile-no-plan", None),
                    detail: None,
                }],
            };
        }
        let several = settings.classes.len() > 1;
        let mut lines = Vec::new();
        for day in days {
            let date = locale.calendar_date(day.date);
            let entries: Vec<&Entry> = day
                .entries
                .iter()
                .filter(|entry| settings.classes.iter().any(|c| in_group(&entry.group, c)))
                .collect();
            if entries.is_empty() {
                lines.push(TextLine {
                    text: locale.text_with("dsbmobile-no-changes", "date", &date),
                    detail: None,
                });
            }
            for entry in entries {
                lines.push(line(entry, &date, several, locale));
            }
        }
        Layout::Text { lines }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Item {
    #[serde(default)]
    detail: String,
    #[serde(default)]
    childs: Vec<Item>,
}

impl Item {
    fn html_pages(&self, urls: &mut Vec<Url>) {
        if let Ok(url) = Url::parse(&self.detail)
            && (url.path().ends_with(".htm") || url.path().ends_with(".html"))
        {
            urls.push(url);
        }
        for child in &self.childs {
            child.html_pages(urls);
        }
    }
}

/// URLs carry the password or the access token, and fetch errors are logged
fn without_url(error: reqwest::Error) -> FetchError {
    error.without_url().into()
}

async fn get(client: &HttpClient, url: Url) -> Result<reqwest::Response, FetchError> {
    client
        .get(url)
        .await
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(without_url)
}

async fn get_json<T: DeserializeOwned>(client: &HttpClient, url: Url) -> Result<T, FetchError> {
    let bytes = get(client, url).await?.bytes().await.map_err(without_url)?;
    serde_json::from_slice(&bytes).map_err(|e| FetchError::InvalidData(e.to_string()))
}

/// Untis writes ISO-8859-1 and says so in a meta tag; UTF-8 only when configured
fn decode(bytes: &[u8]) -> String {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase();
    if head.contains("charset=utf-8") {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        bytes.iter().copied().map(char::from).collect()
    }
}

struct Page {
    date: Date,
    /// `(n, of)` from "Seite n / of"
    number: Option<(u32, u32)>,
    entries: Vec<Entry>,
}

#[derive(Clone, Copy)]
enum Column {
    Period,
    Teacher,
    Subject,
    OriginalSubject,
    Room,
    OriginalRoom,
    Text,
    Other,
}

/// Anything unexpected is an error: a plan read wrongly would show "no changes".
fn parse_page(html: &str) -> Result<Page, String> {
    let document = Html::parse_document(html);
    let title = document
        .select(&selector("div.mon_title"))
        .next()
        .map(text)
        .ok_or("no title")?;
    let (date, number) = parse_title(&title)?;
    let table = document
        .select(&selector("table.mon_list"))
        .next()
        .ok_or("no table")?;

    let mut columns: Option<Vec<Column>> = None;
    let mut group: Option<String> = None;
    let mut entries = Vec::new();
    for row in table.select(&selector("tr")) {
        let cells: Vec<ElementRef> = row
            .children()
            .filter_map(ElementRef::wrap)
            .filter(|cell| matches!(cell.value().name(), "td" | "th"))
            .collect();
        match cells.as_slice() {
            [] => {}
            [first, ..] if first.value().name() == "th" => {
                columns = Some(header(&cells)?);
            }
            [heading]
                if heading
                    .value()
                    .has_class("inline_header", CaseSensitivity::AsciiCaseInsensitive) =>
            {
                group = Some(text(*heading));
            }
            _ => {
                let columns = columns.as_ref().ok_or("a row before the header")?;
                let group = group.as_ref().ok_or("a row without class heading")?;
                if cells.len() != columns.len() {
                    return Err(format!(
                        "{} cells under {} columns",
                        cells.len(),
                        columns.len()
                    ));
                }
                let mut entry = Entry {
                    group: group.clone(),
                    ..Entry::default()
                };
                for (column, cell) in columns.iter().zip(&cells) {
                    let value = text(*cell);
                    match column {
                        Column::Period => entry.period = value,
                        Column::Teacher => entry.teacher = value,
                        Column::Subject => entry.subject = value,
                        Column::OriginalSubject => entry.original_subject = value,
                        Column::Room => entry.room = value,
                        Column::OriginalRoom => entry.original_room = value,
                        Column::Text => entry.text = value,
                        Column::Other => {}
                    }
                }
                entries.push(entry);
            }
        }
    }
    if columns.is_none() {
        return Err("no header".into());
    }
    Ok(Page {
        date,
        number,
        entries,
    })
}

fn selector(css: &str) -> Selector {
    Selector::parse(css).expect("valid selector")
}

/// whitespace and `&nbsp;` collapsed
fn text(element: ElementRef) -> String {
    element
        .text()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Untis lets schools choose the columns; the ones not needed here are skipped
fn header(cells: &[ElementRef]) -> Result<Vec<Column>, String> {
    let columns: Vec<Column> = cells
        .iter()
        .map(|cell| match text(*cell).as_str() {
            "Stunde" => Column::Period,
            "Vertreter" => Column::Teacher,
            "Fach" => Column::Subject,
            "(Fach)" => Column::OriginalSubject,
            "Raum" => Column::Room,
            "(Raum)" => Column::OriginalRoom,
            "Text" | "Vertretungs-Text" => Column::Text,
            _ => Column::Other,
        })
        .collect();
    if columns.iter().any(|c| matches!(c, Column::Period)) {
        Ok(columns)
    } else {
        Err("no column Stunde".into())
    }
}

/// like "4.12.2026 Freitag (Seite 1 / 2)"
fn parse_title(title: &str) -> Result<(Date, Option<(u32, u32)>), String> {
    let invalid = || format!("title {title:?}");
    let date = title.split_whitespace().next().ok_or_else(invalid)?;
    let parts: Vec<i32> = date
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| invalid())?;
    let [day, month, year] = parts[..] else {
        return Err(invalid());
    };
    let date = Date::new(
        i16::try_from(year).map_err(|_| invalid())?,
        i8::try_from(month).map_err(|_| invalid())?,
        i8::try_from(day).map_err(|_| invalid())?,
    )
    .map_err(|_| invalid())?;
    let number = match title.split_once("(Seite ") {
        Some((_, rest)) => {
            let (n, of) = rest
                .trim_end_matches(')')
                .split_once('/')
                .ok_or_else(invalid)?;
            let n = n.trim().parse().map_err(|_| invalid())?;
            let of = of.trim().parse().map_err(|_| invalid())?;
            Some((n, of))
        }
        None => None,
    };
    Ok((date, number))
}

/// joins the pages of each day; a missing page would hide its changes
fn merge(pages: Vec<Page>) -> Result<Data, String> {
    let mut days: BTreeMap<Date, Day> = BTreeMap::new();
    let mut numbers: BTreeMap<Date, Vec<(u32, u32)>> = BTreeMap::new();
    for page in pages {
        days.entry(page.date)
            .or_insert_with(|| Day {
                date: page.date,
                entries: Vec::new(),
            })
            .entries
            .extend(page.entries);
        numbers.entry(page.date).or_default().extend(page.number);
    }
    for (date, mut numbers) in numbers {
        numbers.sort_unstable();
        numbers.dedup();
        let of = numbers.first().map_or(0, |&(_, of)| of);
        if !numbers.into_iter().eq((1..=of).map(|n| (n, of))) {
            return Err(format!("pages missing on {date}"));
        }
    }
    Ok(Data {
        days: days.into_values().collect(),
    })
}

/// Headings may list several classes like "5A, 5B"; leading zeros and case do not count.
fn in_group(group: &str, class: &str) -> bool {
    let normalize = |name: &str| name.trim().trim_start_matches('0').to_lowercase();
    let class = normalize(class);
    !class.is_empty()
        && group
            .split(|c: char| c == ',' || c.is_whitespace())
            .any(|part| normalize(part) == class)
}

fn is_set(value: &str) -> bool {
    !value.is_empty() && value != NONE && value != OPEN
}

fn line(entry: &Entry, date: &str, several: bool, locale: &Locale) -> TextLine {
    let cancelled = entry.subject == NONE || (entry.room == NONE && entry.teacher == NONE);
    // the one taught, or for a cancelled lesson the planned one
    let subject = if !cancelled && is_set(&entry.subject) {
        &entry.subject
    } else {
        &entry.original_subject
    };

    let mut changes = Vec::new();
    let mut details = Vec::new();
    if cancelled {
        let word = locale.text("dsbmobile-cancelled", None);
        // Untis texts often start with it already, like "entfällt, Aufenthalt in …"
        if !entry.text.to_lowercase().starts_with(&word.to_lowercase()) {
            changes.push(word);
        }
    } else {
        let mut args = FluentArgs::new();
        if is_set(&entry.subject)
            && is_set(&entry.original_subject)
            && entry.subject != entry.original_subject
        {
            args.set("original", entry.original_subject.clone());
            changes.push(locale.text("dsbmobile-subject-changed", Some(&args)));
        }
        if is_set(&entry.room) && entry.room != entry.original_room {
            args.set("room", entry.room.clone());
            if is_set(&entry.original_room) {
                args.set("original", entry.original_room.clone());
                changes.push(locale.text("dsbmobile-room-changed", Some(&args)));
            } else {
                changes.push(locale.text("dsbmobile-room", Some(&args)));
            }
        }
        if is_set(&entry.teacher) {
            changes.push(locale.text_with("dsbmobile-teacher", "teacher", &entry.teacher));
        }
        if changes.is_empty() && entry.text.is_empty() {
            changes.push(locale.text("dsbmobile-changed", None));
        }
        if is_set(&entry.room) && entry.room == entry.original_room {
            details.push(locale.text_with("dsbmobile-room", "room", &entry.room));
        }
    }
    if !entry.text.is_empty() {
        changes.push(entry.text.clone());
    }

    let period = period(&entry.period, locale);
    let what = if several {
        format!("{} {subject}", entry.group)
    } else {
        subject.clone()
    };
    let mut args = FluentArgs::new();
    args.set("date", date.to_owned());
    args.set("period", period.clone());
    args.set("subject", what);
    args.set("changes", changes.join(", "));
    let text = locale.text("dsbmobile-line", Some(&args));

    let mut lines = vec![
        format!("{date}, {period}"),
        locale.text_with("dsbmobile-group", "group", &entry.group),
    ];
    lines.extend(changes);
    lines.extend(details);
    TextLine {
        text,
        detail: Some(Detail {
            title: subject.clone(),
            lines,
        }),
    }
}

/// "6 - 7" as "6.–7. Stunde"
fn period(value: &str, locale: &Locale) -> String {
    let mut args = FluentArgs::new();
    match value.split_once('-') {
        Some((first, last)) => {
            args.set("first", first.trim().to_owned());
            args.set("last", last.trim().to_owned());
            locale.text("dsbmobile-periods", Some(&args))
        }
        None => {
            args.set("first", value.trim().to_owned());
            locale.text("dsbmobile-period", Some(&args))
        }
    }
}
