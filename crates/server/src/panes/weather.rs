// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! Weather for one place: the forecast from Open-Meteo, and the official warnings of the
//! DWD (Germany's weather service) through Bright Sky. Places are found with Photon,
//! a search over OpenStreetMap.

use std::time::Duration;

use fluent_bundle::FluentArgs;
use infokiosk_protocol::admin::SearchResult;
use infokiosk_protocol::{
    Detail, Language, Layout, WarningSeverity, Weather as WeatherView, WeatherDay as DayView,
    WeatherHour as HourView, WeatherIcon, WeatherNow as NowView, WeatherWarning as WarningView,
};
use jiff::Timestamp;
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};

use crate::http::HttpClient;
use crate::locale::{Locale, Message};
use crate::pane::{FetchError, Field, FieldKind, PaneType, Schedule, ViewContext};

pub const FORECAST_API: &str = "https://api.open-meteo.com/";
pub const WARNINGS_API: &str = "https://api.brightsky.dev/";
pub const PLACES_API: &str = "https://photon.komoot.io/";
const REFRESH: Duration = Duration::from_secs(30 * 60);
const STALE_AFTER: Duration = Duration::from_secs(2 * 60 * 60);
const HOURS: usize = 24;
const DAYS: usize = 7;
const MAX_SEARCH_RESULTS: u32 = 10;

pub struct Weather;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub place: Place,
}

/// `id` is the position, like `52.52157,13.41128`
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub id: String,
    pub name: String,
}

impl Place {
    /// latitude and longitude
    fn position(&self) -> Option<(f64, f64)> {
        let (latitude, longitude) = self.id.split_once(',')?;
        let latitude: f64 = latitude.trim().parse().ok()?;
        let longitude: f64 = longitude.trim().parse().ok()?;
        ((-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude))
            .then_some((latitude, longitude))
    }
}

/// Values the source left out are `None`. Codes are WMO weather codes, directions in
/// degrees where the wind comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Data {
    pub now: Now,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Now {
    pub code: Option<u16>,
    pub is_day: bool,
    pub temperature: Option<f64>,
    pub feels_like: Option<f64>,
    pub humidity: Option<f64>,
    pub precipitation: Option<f64>,
    pub cloud_cover: Option<f64>,
    pub pressure: Option<f64>,
    pub wind: Option<f64>,
    pub wind_direction: Option<f64>,
    pub gusts: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hour {
    pub time: Timestamp,
    pub code: Option<u16>,
    pub is_day: bool,
    pub temperature: Option<f64>,
    pub precipitation: Option<f64>,
    pub probability: Option<f64>,
    pub wind: Option<f64>,
    pub wind_direction: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Day {
    /// midnight at the place
    pub start: Timestamp,
    pub code: Option<u16>,
    pub max: Option<f64>,
    pub min: Option<f64>,
    pub precipitation: Option<f64>,
    pub probability: Option<f64>,
    pub wind: Option<f64>,
    pub gusts: Option<f64>,
    pub wind_direction: Option<f64>,
    pub sunrise: Option<Timestamp>,
    pub sunset: Option<Timestamp>,
    /// in seconds
    pub sunshine: Option<f64>,
    pub uv_index: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warning {
    pub severity: WarningSeverity,
    pub onset: Option<Timestamp>,
    pub expires: Option<Timestamp>,
    pub de: WarningText,
    pub en: WarningText,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarningText {
    pub headline: String,
    pub description: String,
    pub instruction: String,
}

impl PaneType for Weather {
    const ID: &'static str = "weather";
    const NAME: &'static str = "pane-weather";
    const FIELDS: &'static [Field] = &[Field {
        key: "place",
        label: "weather-place",
        kind: FieldKind::Search,
        required: true,
    }];

    type Settings = Settings;
    type Secrets = crate::pane::Nothing;
    type Data = Data;

    fn validate(settings: &Settings) -> Vec<(String, Message)> {
        match settings.place.position() {
            Some(_) => Vec::new(),
            None => vec![("place".to_owned(), Message::new("config-not-picked"))],
        }
    }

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
        let (latitude, longitude) = settings
            .place
            .position()
            .ok_or_else(|| FetchError::InvalidData(format!("place {:?}", settings.place.id)))?;
        let forecast = forecast(latitude, longitude, client).await?;
        let warnings = warnings(latitude, longitude, client).await?;
        Ok(Data {
            warnings,
            ..forecast
        })
    }

    fn view(settings: &Settings, data: &Data, ctx: &ViewContext) -> Layout {
        let locale = &ctx.locale;
        let local = ctx.now.to_zoned_datetime(locale.time_zone.clone());
        let today = local.date();
        let hour_start = local
            .with()
            .minute(0)
            .second(0)
            .subsec_nanosecond(0)
            .build()
            .map_or(ctx.now, |start| start.timestamp());
        let date_of = |at: Timestamp| at.to_zoned_datetime(locale.time_zone.clone()).date();
        let days: Vec<&Day> = data
            .days
            .iter()
            .filter(|day| date_of(day.start) >= today)
            .take(DAYS)
            .collect();
        let today_data = days.first().filter(|day| date_of(day.start) == today);

        let mut warnings: Vec<&Warning> = data
            .warnings
            .iter()
            .filter(|w| w.expires.is_none_or(|expires| expires > ctx.now))
            .collect();
        warnings.sort_by_key(|w| (std::cmp::Reverse(rank(w.severity)), w.onset));

        Layout::Weather(Box::new(WeatherView {
            place: settings.place.name.clone(),
            warnings: warnings
                .into_iter()
                .map(|w| warning_view(w, locale, ctx.now))
                .collect(),
            now: now_view(&data.now, today_data.copied(), locale),
            hours: data
                .hours
                .iter()
                .filter(|hour| hour.time >= hour_start)
                .take(HOURS)
                .map(|hour| hour_view(hour, locale))
                .collect(),
            days: days
                .iter()
                .enumerate()
                .map(|(i, day)| day_view(day, i, locale))
                .collect(),
        }))
    }

    async fn search(
        _field: &str,
        query: &str,
        client: &HttpClient,
    ) -> Result<Vec<SearchResult>, FetchError> {
        find_places(query, client).await
    }
}

fn rank(severity: WarningSeverity) -> u8 {
    match severity {
        WarningSeverity::Minor => 0,
        WarningSeverity::Moderate => 1,
        WarningSeverity::Severe => 2,
        WarningSeverity::Extreme => 3,
    }
}

fn icon(code: Option<u16>, is_day: bool) -> WeatherIcon {
    let by_daylight = |day, night| if is_day { day } else { night };
    match code {
        Some(0) => by_daylight(WeatherIcon::ClearDay, WeatherIcon::ClearNight),
        Some(1 | 2) => by_daylight(WeatherIcon::PartlyCloudyDay, WeatherIcon::PartlyCloudyNight),
        Some(3) => WeatherIcon::Overcast,
        Some(45 | 48) => WeatherIcon::Fog,
        Some(51 | 53 | 55) => WeatherIcon::Drizzle,
        Some(56 | 57 | 66 | 67) => WeatherIcon::Sleet,
        Some(61 | 63 | 65) => WeatherIcon::Rain,
        Some(71 | 73 | 75 | 77) => WeatherIcon::Snow,
        Some(80..=82) => by_daylight(WeatherIcon::ShowersDay, WeatherIcon::ShowersNight),
        Some(85 | 86) => by_daylight(WeatherIcon::SnowShowersDay, WeatherIcon::SnowShowersNight),
        Some(95) => WeatherIcon::Thunderstorms,
        Some(96 | 99) => WeatherIcon::Hail,
        _ => WeatherIcon::Unknown,
    }
}

fn condition(code: Option<u16>, locale: &Locale) -> String {
    match code {
        Some(code) => locale.text_with("weather-condition", "code", code),
        None => String::new(),
    }
}

/// with a real minus sign, and without "-0°"
fn degrees(value: Option<f64>) -> String {
    match value.map(f64::round) {
        None => "–".to_owned(),
        Some(v) if v < 0.0 => format!("−{}°", -v),
        Some(v) => format!("{}°", v.abs()),
    }
}

fn number(value: f64, decimals: usize, locale: &Locale) -> String {
    let text = format!("{value:.decimals$}");
    match locale.language {
        Language::De => text.replace('.', ","),
        Language::En => text,
    }
}

fn with_unit(value: Option<f64>, unit: &str) -> String {
    value.map_or_else(|| "–".to_owned(), |v| format!("{v:.0} {unit}"))
}

/// empty when less than would show
fn millimetres(value: Option<f64>, locale: &Locale) -> String {
    match value {
        Some(v) if v >= 0.05 => format!("{} mm", number(v, 1, locale)),
        _ => String::new(),
    }
}

fn direction(degrees: Option<f64>) -> Option<u16> {
    degrees.map(|d| (d.round().rem_euclid(360.0)) as u16)
}

/// the compass point, like `sw`, for the translated name
fn compass(degrees: f64) -> &'static str {
    const POINTS: [&str; 8] = ["n", "ne", "e", "se", "s", "sw", "w", "nw"];
    POINTS[((degrees.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8]
}

fn time(at: Option<Timestamp>, locale: &Locale) -> String {
    at.map(|at| locale.time(at)).unwrap_or_default()
}

fn now_view(now: &Now, today: Option<&Day>, locale: &Locale) -> NowView {
    NowView {
        icon: icon(now.code, now.is_day),
        condition: condition(now.code, locale),
        temperature: degrees(now.temperature),
        feels_like: locale.text_with("weather-feels-like", "temperature", degrees(now.feels_like)),
        wind: with_unit(now.wind, "km/h"),
        wind_direction: direction(now.wind_direction),
        gusts: locale.text_with("weather-gusts", "speed", with_unit(now.gusts, "km/h")),
        humidity: with_unit(now.humidity, "%"),
        pressure: with_unit(now.pressure, "hPa"),
        cloud_cover: with_unit(now.cloud_cover, "%"),
        precipitation: millimetres(now.precipitation, locale),
        sunrise: time(today.and_then(|day| day.sunrise), locale),
        sunset: time(today.and_then(|day| day.sunset), locale),
    }
}

fn hour_view(hour: &Hour, locale: &Locale) -> HourView {
    HourView {
        time: locale.time(hour.time),
        icon: icon(hour.code, hour.is_day),
        temperature: degrees(hour.temperature),
        precipitation: millimetres(hour.precipitation, locale),
        probability: with_unit(hour.probability, "%"),
        wind: with_unit(hour.wind, "km/h"),
        wind_direction: direction(hour.wind_direction),
    }
}

fn day_view(day: &Day, index: usize, locale: &Locale) -> DayView {
    let date = day.start.to_zoned_datetime(locale.time_zone.clone()).date();
    let label = match index {
        0 => locale.text("weather-today", None),
        1 => locale.text("weather-tomorrow", None),
        _ => {
            let mut args = FluentArgs::new();
            args.set(
                "weekday",
                locale.text_with(
                    "weekday-short",
                    "weekday",
                    i64::from(date.weekday().to_monday_one_offset()),
                ),
            );
            args.set("day", date.day());
            locale.text("weather-day", Some(&args))
        }
    };
    let condition = condition(day.code, locale);

    let mut lines = vec![condition.clone()];
    let mut args = FluentArgs::new();
    args.set("max", degrees(day.max));
    args.set("min", degrees(day.min));
    lines.push(locale.text("weather-day-temperatures", Some(&args)));
    let mut args = FluentArgs::new();
    args.set(
        "amount",
        format!("{} mm", number(day.precipitation.unwrap_or(0.0), 1, locale)),
    );
    args.set("probability", with_unit(day.probability, "%"));
    lines.push(locale.text("weather-day-precipitation", Some(&args)));
    let mut args = FluentArgs::new();
    args.set("direction", day.wind_direction.map_or("", compass));
    args.set("speed", with_unit(day.wind, "km/h"));
    args.set("gusts", with_unit(day.gusts, "km/h"));
    lines.push(locale.text("weather-day-wind", Some(&args)));
    if let Some(seconds) = day.sunshine {
        lines.push(locale.text_with(
            "weather-day-sunshine",
            "hours",
            number(seconds / 3600.0, 1, locale),
        ));
    }
    if let Some(uv) = day.uv_index {
        lines.push(locale.text_with("weather-day-uv", "index", number(uv, 0, locale)));
    }
    if day.sunrise.is_some() || day.sunset.is_some() {
        let mut args = FluentArgs::new();
        args.set("sunrise", time(day.sunrise, locale));
        args.set("sunset", time(day.sunset, locale));
        lines.push(locale.text("weather-day-sun", Some(&args)));
    }

    DayView {
        label,
        today: index == 0,
        icon: icon(day.code, true),
        condition,
        max: degrees(day.max),
        min: degrees(day.min),
        precipitation: millimetres(day.precipitation, locale),
        probability: with_unit(day.probability, "%"),
        wind: with_unit(day.wind, "km/h"),
        wind_direction: direction(day.wind_direction),
        sunrise: time(day.sunrise, locale),
        sunset: time(day.sunset, locale),
        detail: Detail {
            title: locale.calendar_date(date),
            lines,
        },
    }
}

fn warning_view(warning: &Warning, locale: &Locale, now: Timestamp) -> WarningView {
    let text = match locale.language {
        Language::En if !warning.en.headline.is_empty() => &warning.en,
        _ => &warning.de,
    };
    let moment = |at: Timestamp| locale.moment(at, now);
    let time = match (warning.onset.filter(|onset| *onset > now), warning.expires) {
        (Some(onset), Some(expires)) => {
            let mut args = FluentArgs::new();
            args.set("from", moment(onset));
            args.set("to", moment(expires));
            locale.text("weather-warning-from-to", Some(&args))
        }
        (Some(onset), None) => locale.text_with("weather-warning-from", "from", moment(onset)),
        (None, Some(expires)) => locale.text_with("weather-warning-until", "to", moment(expires)),
        (None, None) => String::new(),
    };
    let mut lines = vec![time.clone()];
    for part in [&text.description, &text.instruction] {
        if !part.trim().is_empty() {
            lines.push(String::new());
            lines.extend(
                part.lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned),
            );
        }
    }
    WarningView {
        severity: warning.severity,
        title: text.headline.clone(),
        time,
        detail: Detail {
            title: text.headline.clone(),
            lines,
        },
    }
}

fn api_url(api: &str, path: &str) -> Result<Url, FetchError> {
    Url::parse(api)
        .and_then(|base| base.join(path))
        .map_err(|e| FetchError::InvalidData(e.to_string()))
}

fn parse<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, FetchError> {
    serde_json::from_str(text).map_err(|e| FetchError::InvalidData(e.to_string()))
}

async fn get_text(client: &HttpClient, url: Url) -> Result<String, FetchError> {
    Ok(client
        .get(url)
        .await
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?)
}

const CURRENT: &str = "temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,is_day,precipitation,cloud_cover,pressure_msl,wind_speed_10m,wind_direction_10m,wind_gusts_10m";
const HOURLY: &str = "temperature_2m,weather_code,is_day,precipitation,precipitation_probability,wind_speed_10m,wind_direction_10m";
const DAILY: &str = "weather_code,temperature_2m_max,temperature_2m_min,precipitation_sum,precipitation_probability_max,wind_speed_10m_max,wind_gusts_10m_max,wind_direction_10m_dominant,sunrise,sunset,sunshine_duration,uv_index_max";

/// [`Data`] without warnings
async fn forecast(latitude: f64, longitude: f64, client: &HttpClient) -> Result<Data, FetchError> {
    let mut url = api_url(FORECAST_API, "v1/forecast")?;
    url.query_pairs_mut()
        .append_pair("latitude", &latitude.to_string())
        .append_pair("longitude", &longitude.to_string())
        // days from midnight to midnight at the place
        .append_pair("timezone", "auto")
        .append_pair("timeformat", "unixtime")
        .append_pair("forecast_days", &DAYS.to_string())
        // a day more than shown, so the hours reach on until the next fetch and beyond
        .append_pair("forecast_hours", &(2 * HOURS).to_string())
        .append_pair("current", CURRENT)
        .append_pair("hourly", HOURLY)
        .append_pair("daily", DAILY);
    let answer: api::Forecast = parse(&get_text(client, url).await?)?;
    answer.into_data()
}

/// none outside Germany, where Bright Sky answers 404
async fn warnings(
    latitude: f64,
    longitude: f64,
    client: &HttpClient,
) -> Result<Vec<Warning>, FetchError> {
    let mut url = api_url(WARNINGS_API, "alerts")?;
    url.query_pairs_mut()
        .append_pair("lat", &latitude.to_string())
        .append_pair("lon", &longitude.to_string());
    let response = client.get(url).await.send().await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }
    let answer: api::Alerts = parse(&response.error_for_status()?.text().await?)?;
    Ok(answer
        .alerts
        .into_iter()
        .map(api::Alert::into_warning)
        .collect())
}

async fn find_places(query: &str, client: &HttpClient) -> Result<Vec<SearchResult>, FetchError> {
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut url = api_url(PLACES_API, "api/")?;
    url.query_pairs_mut()
        .append_pair("q", query.trim())
        .append_pair("limit", &MAX_SEARCH_RESULTS.to_string())
        .append_pair("lang", "de");
    let found: api::Places = parse(&get_text(client, url).await?)?;
    Ok(found
        .features
        .into_iter()
        .filter_map(api::Feature::into_result)
        .collect())
}

/// the parts of the sources' answers that are used
mod api {
    use infokiosk_protocol::WarningSeverity;
    use infokiosk_protocol::admin::SearchResult;
    use jiff::Timestamp;
    use serde::Deserialize;

    use crate::pane::FetchError;

    #[derive(Deserialize)]
    pub struct Forecast {
        current: Current,
        hourly: Hourly,
        daily: Daily,
    }

    #[derive(Deserialize)]
    struct Current {
        temperature_2m: Option<f64>,
        apparent_temperature: Option<f64>,
        relative_humidity_2m: Option<f64>,
        weather_code: Option<u16>,
        is_day: Option<u8>,
        precipitation: Option<f64>,
        cloud_cover: Option<f64>,
        pressure_msl: Option<f64>,
        wind_speed_10m: Option<f64>,
        wind_direction_10m: Option<f64>,
        wind_gusts_10m: Option<f64>,
    }

    #[derive(Deserialize)]
    struct Hourly {
        time: Vec<i64>,
        temperature_2m: Vec<Option<f64>>,
        weather_code: Vec<Option<u16>>,
        is_day: Vec<Option<u8>>,
        precipitation: Vec<Option<f64>>,
        precipitation_probability: Vec<Option<f64>>,
        wind_speed_10m: Vec<Option<f64>>,
        wind_direction_10m: Vec<Option<f64>>,
    }

    #[derive(Deserialize)]
    struct Daily {
        time: Vec<i64>,
        weather_code: Vec<Option<u16>>,
        temperature_2m_max: Vec<Option<f64>>,
        temperature_2m_min: Vec<Option<f64>>,
        precipitation_sum: Vec<Option<f64>>,
        precipitation_probability_max: Vec<Option<f64>>,
        wind_speed_10m_max: Vec<Option<f64>>,
        wind_gusts_10m_max: Vec<Option<f64>>,
        wind_direction_10m_dominant: Vec<Option<f64>>,
        sunrise: Vec<Option<i64>>,
        sunset: Vec<Option<i64>>,
        sunshine_duration: Vec<Option<f64>>,
        uv_index_max: Vec<Option<f64>>,
    }

    /// the value at `i` of a column, which may be shorter than the times
    fn at<T: Copy>(column: &[Option<T>], i: usize) -> Option<T> {
        column.get(i).copied().flatten()
    }

    fn timestamp(seconds: i64) -> Result<Timestamp, FetchError> {
        Timestamp::from_second(seconds).map_err(|e| FetchError::InvalidData(e.to_string()))
    }

    impl Forecast {
        pub fn into_data(self) -> Result<super::Data, FetchError> {
            let c = self.current;
            let now = super::Now {
                code: c.weather_code,
                is_day: c.is_day != Some(0),
                temperature: c.temperature_2m,
                feels_like: c.apparent_temperature,
                humidity: c.relative_humidity_2m,
                precipitation: c.precipitation,
                cloud_cover: c.cloud_cover,
                pressure: c.pressure_msl,
                wind: c.wind_speed_10m,
                wind_direction: c.wind_direction_10m,
                gusts: c.wind_gusts_10m,
            };
            let h = &self.hourly;
            let hours = h
                .time
                .iter()
                .enumerate()
                .map(|(i, &time)| {
                    Ok(super::Hour {
                        time: timestamp(time)?,
                        code: at(&h.weather_code, i),
                        is_day: at(&h.is_day, i) != Some(0),
                        temperature: at(&h.temperature_2m, i),
                        precipitation: at(&h.precipitation, i),
                        probability: at(&h.precipitation_probability, i),
                        wind: at(&h.wind_speed_10m, i),
                        wind_direction: at(&h.wind_direction_10m, i),
                    })
                })
                .collect::<Result<_, FetchError>>()?;
            let d = &self.daily;
            let days = d
                .time
                .iter()
                .enumerate()
                .map(|(i, &start)| {
                    Ok(super::Day {
                        start: timestamp(start)?,
                        code: at(&d.weather_code, i),
                        max: at(&d.temperature_2m_max, i),
                        min: at(&d.temperature_2m_min, i),
                        precipitation: at(&d.precipitation_sum, i),
                        probability: at(&d.precipitation_probability_max, i),
                        wind: at(&d.wind_speed_10m_max, i),
                        gusts: at(&d.wind_gusts_10m_max, i),
                        wind_direction: at(&d.wind_direction_10m_dominant, i),
                        sunrise: at(&d.sunrise, i).map(timestamp).transpose()?,
                        sunset: at(&d.sunset, i).map(timestamp).transpose()?,
                        sunshine: at(&d.sunshine_duration, i),
                        uv_index: at(&d.uv_index_max, i),
                    })
                })
                .collect::<Result<_, FetchError>>()?;
            Ok(super::Data {
                now,
                hours,
                days,
                warnings: Vec::new(),
            })
        }
    }

    #[derive(Deserialize)]
    pub struct Alerts {
        pub alerts: Vec<Alert>,
    }

    #[derive(Deserialize)]
    pub struct Alert {
        onset: Option<Timestamp>,
        expires: Option<Timestamp>,
        severity: Option<String>,
        headline_de: Option<String>,
        headline_en: Option<String>,
        description_de: Option<String>,
        description_en: Option<String>,
        instruction_de: Option<String>,
        instruction_en: Option<String>,
    }

    impl Alert {
        pub fn into_warning(self) -> super::Warning {
            let text = |headline: Option<String>,
                        description: Option<String>,
                        instruction: Option<String>| super::WarningText {
                headline: headline.unwrap_or_default(),
                description: description.unwrap_or_default(),
                instruction: instruction.unwrap_or_default(),
            };
            super::Warning {
                severity: match self.severity.as_deref() {
                    Some("moderate") => WarningSeverity::Moderate,
                    Some("severe") => WarningSeverity::Severe,
                    Some("extreme") => WarningSeverity::Extreme,
                    _ => WarningSeverity::Minor,
                },
                onset: self.onset,
                expires: self.expires,
                de: text(self.headline_de, self.description_de, self.instruction_de),
                en: text(self.headline_en, self.description_en, self.instruction_en),
            }
        }
    }

    #[derive(Deserialize)]
    pub struct Places {
        pub features: Vec<Feature>,
    }

    #[derive(Deserialize)]
    pub struct Feature {
        geometry: Geometry,
        properties: Properties,
    }

    #[derive(Deserialize)]
    struct Geometry {
        /// longitude, latitude
        coordinates: Vec<f64>,
    }

    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Properties {
        name: Option<String>,
        street: Option<String>,
        housenumber: Option<String>,
        postcode: Option<String>,
        city: Option<String>,
        district: Option<String>,
        state: Option<String>,
        country: Option<String>,
    }

    impl Feature {
        /// named "Alexanderplatz, Berlin" or "Dircksenstraße 2, 10179 Berlin"
        pub fn into_result(self) -> Option<SearchResult> {
            let [longitude, latitude] = self.geometry.coordinates[..] else {
                return None;
            };
            let p = self.properties;
            let street = p.street.as_ref().map(|street| match &p.housenumber {
                Some(number) => format!("{street} {number}"),
                None => street.clone(),
            });
            let first = p.name.clone().or(street).or_else(|| p.city.clone())?;
            let town = [p.postcode.as_deref(), p.city.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            let name = if town.is_empty() || p.city.as_deref() == Some(first.as_str()) {
                first
            } else {
                format!("{first}, {town}")
            };
            let detail = [p.district, p.state, p.country]
                .into_iter()
                .flatten()
                .filter(|part| Some(part) != p.city.as_ref())
                .collect::<Vec<_>>()
                .join(", ");
            Some(SearchResult {
                id: format!("{latitude:.5},{longitude:.5}"),
                name,
                detail,
            })
        }
    }
}
