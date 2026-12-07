// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! Departures from a public transport stop in Berlin, from the BVG's HAFAS through the
//! community API at v6.bvg.transport.rest. It covers S-Bahn and regional trains too.

use std::time::Duration;

use infokiosk_protocol::admin::SearchResult;
use infokiosk_protocol::{
    Departure as DepartureView, Departures as DeparturesView, Detail, Layout, Product, StopLine,
};
use jiff::Timestamp;
use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::http::HttpClient;
use crate::locale::Locale;
use crate::pane::{FetchError, Field, FieldKind, PaneType, Schedule, ViewContext};

pub const API: &str = "https://v6.bvg.transport.rest/";
/// another instance of the API, like a self-hosted one, or a mock in end-to-end tests
const API_VARIABLE: &str = "INFOKIOSK_BVG_API";
const REFRESH: Duration = Duration::from_secs(60);
const STALE_AFTER: Duration = Duration::from_secs(5 * 60);
/// minutes of departures per fetch
const DURATION: u32 = 60;
/// the display has room for a dozen, more only by scrolling
const MAX_SHOWN: usize = 40;
const MAX_SEARCH_RESULTS: u32 = 10;

pub struct Departures;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub stop: Stop,
    /// show only these lines, ignoring case; all when empty
    #[serde(default)]
    pub lines: Vec<String>,
    /// show only directions containing one of these, ignoring case; all when empty
    #[serde(default)]
    pub directions: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stop {
    pub id: String,
    pub name: String,
}

impl Settings {
    fn shows_line(&self, name: &str) -> bool {
        self.lines.is_empty()
            || self
                .lines
                .iter()
                .any(|line| line.trim().eq_ignore_ascii_case(name))
    }

    fn shows(&self, departure: &Departure) -> bool {
        let line_fits = self.shows_line(&departure.line);
        let direction = departure.direction.to_lowercase();
        let direction_fits = self.directions.is_empty()
            || self
                .directions
                .iter()
                .map(|part| part.trim().to_lowercase())
                .any(|part| !part.is_empty() && direction.contains(&part));
        line_fits && direction_fits
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Data {
    /// the chosen start for [`PaneType::fetch_at`], `None` when the list follows the clock
    pub at: Option<Timestamp>,
    /// all lines, so changing the filters needs no new fetch
    pub departures: Vec<Departure>,
    /// the lines serving the stop, sorted like on the signs there; empty for other times
    #[serde(default)]
    pub lines: Vec<StopLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Departure {
    pub line: String,
    pub product: Product,
    pub direction: String,
    pub planned: Timestamp,
    /// with real-time data
    pub expected: Option<Timestamp>,
    /// in seconds
    pub delay: Option<i64>,
    pub cancelled: bool,
    pub platform: String,
    /// disruptions and changes, in German
    pub remarks: Vec<String>,
}

impl Departure {
    fn time(&self) -> Timestamp {
        self.expected.unwrap_or(self.planned)
    }
}

impl PaneType for Departures {
    const ID: &'static str = "departures";
    const NAME: &'static str = "pane-departures";
    const FIELDS: &'static [Field] = &[
        Field {
            key: "stop",
            label: "departures-stop",
            kind: FieldKind::Search,
            required: true,
        },
        Field {
            key: "lines",
            label: "departures-lines",
            kind: FieldKind::List,
            required: false,
        },
        Field {
            key: "directions",
            label: "departures-directions",
            kind: FieldKind::List,
            required: false,
        },
    ];

    type Settings = Settings;
    type Secrets = crate::pane::Nothing;
    type Data = Data;

    fn schedule(_settings: &Settings) -> Schedule {
        Schedule {
            refresh: Some(REFRESH),
            stale_after: Some(STALE_AFTER),
        }
    }

    async fn fetch(
        settings: &Settings,
        _secrets: &Self::Secrets,
        client: &HttpClient,
    ) -> Result<Data, FetchError> {
        Ok(Data {
            at: None,
            departures: departures(settings, None, client).await?,
            lines: lines(settings, client).await?,
        })
    }

    async fn fetch_at(
        settings: &Settings,
        _secrets: &Self::Secrets,
        client: &HttpClient,
        at: Timestamp,
    ) -> Option<Result<Data, FetchError>> {
        Some(
            departures(settings, Some(at), client)
                .await
                .map(|departures| Data {
                    at: Some(at),
                    departures,
                    lines: Vec::new(),
                }),
        )
    }

    fn view(settings: &Settings, data: &Data, ctx: &ViewContext) -> Layout {
        let locale = &ctx.locale;
        // a departure stays listed during its minute
        let from = data.at.unwrap_or_else(|| {
            ctx.now
                .round(
                    jiff::TimestampRound::new()
                        .smallest(jiff::Unit::Minute)
                        .mode(jiff::RoundMode::Trunc),
                )
                .unwrap_or(ctx.now)
        });
        let mut shown: Vec<&Departure> = data
            .departures
            .iter()
            .filter(|d| d.time() >= from && settings.shows(d))
            .collect();
        shown.sort_by_key(|d| (d.time(), d.planned));
        Layout::Departures(Box::new(DeparturesView {
            stop: place_name(&settings.stop.name),
            from: from
                .to_zoned_datetime(locale.time_zone.clone())
                .strftime("%Y-%m-%dT%H:%M")
                .to_string(),
            lines: data
                .lines
                .iter()
                .filter(|line| settings.shows_line(&line.name))
                .cloned()
                .collect(),
            departures: shown
                .into_iter()
                .take(MAX_SHOWN)
                .map(|d| view(d, locale))
                .collect(),
        }))
    }

    async fn search(
        _field: &str,
        query: &str,
        client: &HttpClient,
    ) -> Result<Vec<SearchResult>, FetchError> {
        find_stops(query, client).await
    }
}

fn default_api() -> String {
    std::env::var(API_VARIABLE).unwrap_or_else(|_| API.to_owned())
}

/// without the city most stops end with, like "S+U Alexanderplatz Bhf (Berlin)"
fn place_name(name: &str) -> String {
    name.replace(" (Berlin)", "").trim().to_owned()
}

fn view(departure: &Departure, locale: &Locale) -> DepartureView {
    let local =
        |at: Timestamp| Locale::clock_time(at.to_zoned_datetime(locale.time_zone.clone()).time());
    let line = departure.line.clone();
    let direction = place_name(&departure.direction);
    // rounded the way departure boards do, a few seconds late is on time
    let delay = departure
        .delay
        .map(|seconds| i32::try_from(seconds.div_euclid(60)).unwrap_or(0));

    let mut lines = vec![if departure.cancelled {
        locale.text_with("departures-cancelled-at", "time", local(departure.planned))
    } else if delay.is_some_and(|minutes| minutes > 0) {
        let mut args = fluent_bundle::FluentArgs::new();
        args.set("time", local(departure.time()));
        args.set("planned", local(departure.planned));
        locale.text("departures-late-at", Some(&args))
    } else {
        locale.text_with("departures-at", "time", local(departure.time()))
    }];
    if !departure.platform.is_empty() {
        lines.push(platform(departure, locale));
    }
    if !departure.remarks.is_empty() {
        lines.push(String::new());
        lines.extend(departure.remarks.iter().cloned());
    }

    DepartureView {
        line: line.clone(),
        product: departure.product,
        direction: direction.clone(),
        time: local(departure.planned),
        delay,
        cancelled: departure.cancelled,
        platform: departure.platform.clone(),
        note: !departure.remarks.is_empty(),
        detail: Detail {
            title: format!("{line} → {direction}"),
            lines,
        },
    }
}

fn platform(departure: &Departure, locale: &Locale) -> String {
    let rail = matches!(
        departure.product,
        Product::Suburban | Product::Subway | Product::Regional | Product::Express
    );
    if rail {
        locale.text_with("departures-track", "platform", departure.platform.clone())
    } else {
        let stand = departure
            .platform
            .trim_start_matches("Pos.")
            .trim()
            .to_owned();
        locale.text_with("departures-stand", "platform", stand)
    }
}

fn api_url(api: &str, path: &str) -> Result<Url, FetchError> {
    Url::parse(api)
        .and_then(|base| base.join(path))
        .map_err(|e| FetchError::InvalidData(e.to_string()))
}

async fn get_json<T: serde::de::DeserializeOwned>(
    client: &HttpClient,
    url: Url,
) -> Result<T, FetchError> {
    let text = client
        .get(url)
        .await
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    serde_json::from_str(&text).map_err(|e| FetchError::InvalidData(e.to_string()))
}

async fn departures(
    settings: &Settings,
    at: Option<Timestamp>,
    client: &HttpClient,
) -> Result<Vec<Departure>, FetchError> {
    let mut url = api_url(&default_api(), "stops/")?;
    url.path_segments_mut()
        .map_err(|()| FetchError::InvalidData("API URL without path".into()))?
        .pop_if_empty()
        .push(&settings.stop.id)
        .push("departures");
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("duration", &DURATION.to_string())
            .append_pair("remarks", "true")
            .append_pair("language", "de")
            .append_pair("linesOfStops", "false");
        if let Some(at) = at {
            query.append_pair("when", &at.to_string());
        }
    }
    let answer: api::Departures = get_json(client, url).await?;
    Ok(answer
        .departures
        .into_iter()
        .filter_map(api::Departure::into_departure)
        .collect())
}

/// One entry per line name. Replacement buses run under the name of the train they
/// replace, so a train's product wins over the bus.
async fn lines(settings: &Settings, client: &HttpClient) -> Result<Vec<StopLine>, FetchError> {
    let mut url = api_url(&default_api(), "stops/")?;
    url.path_segments_mut()
        .map_err(|()| FetchError::InvalidData("API URL without path".into()))?
        .pop_if_empty()
        .push(&settings.stop.id);
    url.query_pairs_mut()
        .append_pair("linesOfStops", "true")
        .append_pair("language", "de");
    let stop: api::Stop = get_json(client, url).await?;
    let mut lines: Vec<StopLine> = Vec::new();
    for line in stop.lines() {
        match lines.iter_mut().find(|known| known.name == line.name) {
            Some(known) if known.product == Product::Bus => known.product = line.product,
            Some(_) => {}
            None => lines.push(line),
        }
    }
    lines.sort_by(|a, b| {
        (sign_order(a.product), natural_key(&a.name))
            .cmp(&(sign_order(b.product), natural_key(&b.name)))
    });
    Ok(lines)
}

fn sign_order(product: Product) -> u8 {
    match product {
        Product::Suburban => 0,
        Product::Subway => 1,
        Product::Tram => 2,
        Product::Bus => 3,
        Product::Ferry => 4,
        Product::Regional => 5,
        Product::Express => 6,
        Product::Other => 7,
    }
}

/// "M4" before "M10", "100" before "N2": letters first, then the number by value
fn natural_key(name: &str) -> (String, u32, String) {
    let prefix: String = name.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let rest = &name[prefix.len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let number = digits.parse().unwrap_or(0);
    (prefix, number, rest[digits.len()..].to_owned())
}

/// the stops whose name matches `query`
async fn find_stops(query: &str, client: &HttpClient) -> Result<Vec<SearchResult>, FetchError> {
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut url = api_url(&default_api(), "locations")?;
    url.query_pairs_mut()
        .append_pair("query", query.trim())
        .append_pair("results", &MAX_SEARCH_RESULTS.to_string())
        .append_pair("stops", "true")
        .append_pair("addresses", "false")
        .append_pair("poi", "false")
        .append_pair("language", "de");
    let found: Vec<api::Location> = get_json(client, url).await?;
    Ok(found
        .into_iter()
        .filter(|location| matches!(location.kind.as_str(), "stop" | "station"))
        .filter_map(|location| {
            Some(SearchResult {
                id: location.id?,
                name: location.name?,
                detail: location.products.short_names(),
            })
        })
        .collect())
}

/// the parts of the API's answers that are used
mod api {
    use infokiosk_protocol::Product;
    use jiff::Timestamp;
    use serde::Deserialize;

    #[derive(Deserialize)]
    pub struct Departures {
        pub departures: Vec<Departure>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Departure {
        when: Option<Timestamp>,
        planned_when: Option<Timestamp>,
        delay: Option<i64>,
        platform: Option<String>,
        planned_platform: Option<String>,
        direction: Option<String>,
        line: Option<Line>,
        #[serde(default)]
        remarks: Vec<Remark>,
        cancelled: Option<bool>,
    }

    #[derive(Deserialize)]
    struct Line {
        name: Option<String>,
        product: Option<String>,
    }

    #[derive(Deserialize)]
    struct Remark {
        #[serde(rename = "type")]
        kind: String,
        summary: Option<String>,
        text: Option<String>,
    }

    impl Departure {
        /// `None` without line or time, which the stop's board would not list either
        pub fn into_departure(self) -> Option<super::Departure> {
            let line = self.line?;
            let planned = self.planned_when.or(self.when)?;
            let cancelled = self.cancelled.unwrap_or(false);
            let mut remarks: Vec<String> = Vec::new();
            // hints are about bicycles and accessibility, the same for every trip
            for remark in self
                .remarks
                .into_iter()
                .filter(|r| matches!(r.kind.as_str(), "status" | "warning"))
            {
                for text in [remark.summary, remark.text].into_iter().flatten() {
                    let text = plain_text(&text);
                    if !text.is_empty() && !remarks.contains(&text) {
                        remarks.push(text);
                    }
                }
            }
            Some(super::Departure {
                line: line.name?.trim().to_owned(),
                product: product(line.product.as_deref().unwrap_or_default()),
                direction: self.direction.unwrap_or_default().trim().to_owned(),
                planned,
                expected: if cancelled { None } else { self.when },
                delay: self.delay.filter(|_| !cancelled),
                cancelled,
                platform: self
                    .platform
                    .or(self.planned_platform)
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                remarks,
            })
        }
    }

    fn product(name: &str) -> Product {
        match name {
            "suburban" => Product::Suburban,
            "subway" => Product::Subway,
            "tram" => Product::Tram,
            "bus" => Product::Bus,
            "ferry" => Product::Ferry,
            "regional" => Product::Regional,
            "express" => Product::Express,
            _ => Product::Other,
        }
    }

    /// warnings come as HTML
    fn plain_text(html: &str) -> String {
        let mut text = String::new();
        let mut in_tag = false;
        for c in html.chars() {
            match c {
                '<' => {
                    in_tag = true;
                    text.push(' ');
                }
                '>' => in_tag = false,
                c if !in_tag => text.push(c),
                _ => {}
            }
        }
        let text = text
            .replace("&nbsp;", " ")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&amp;", "&");
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[derive(Deserialize)]
    pub struct Stop {
        #[serde(default)]
        lines: Vec<Line>,
    }

    impl Stop {
        pub fn lines(self) -> impl Iterator<Item = super::StopLine> {
            self.lines.into_iter().filter_map(|line| {
                Some(super::StopLine {
                    name: line.name?.trim().to_owned(),
                    product: product(line.product.as_deref().unwrap_or_default()),
                })
            })
        }
    }

    #[derive(Deserialize)]
    pub struct Location {
        #[serde(rename = "type")]
        pub kind: String,
        pub id: Option<String>,
        pub name: Option<String>,
        #[serde(default)]
        pub products: Products,
    }

    #[derive(Default, Deserialize)]
    pub struct Products {
        #[serde(default)]
        suburban: bool,
        #[serde(default)]
        subway: bool,
        #[serde(default)]
        tram: bool,
        #[serde(default)]
        bus: bool,
        #[serde(default)]
        ferry: bool,
        #[serde(default)]
        express: bool,
        #[serde(default)]
        regional: bool,
    }

    impl Products {
        /// like on the signs at the stop: "S U Bus"
        pub fn short_names(&self) -> String {
            [
                (self.suburban, "S"),
                (self.subway, "U"),
                (self.tram, "Tram"),
                (self.bus, "Bus"),
                (self.ferry, "F"),
                (self.regional, "RE"),
                (self.express, "IC"),
            ]
            .into_iter()
            .filter(|(has, _)| *has)
            .map(|(_, name)| name)
            .collect::<Vec<_>>()
            .join(" ")
        }
    }
}
