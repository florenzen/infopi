// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The weather pane against a mock server with a forecast recorded from Open-Meteo for
//! Berlin, warnings shaped like Bright Sky's from real DWD warnings with moved times, and
//! places from Photon.

use std::time::Duration;

use infokiosk_protocol::{Language, Layout, WarningSeverity, Weather as WeatherView, WeatherIcon};
use infokiosk_server::http::HttpClient;
use infokiosk_server::locale::Locale;
use infokiosk_server::pane::{FetchError, Nothing, PaneType, ViewContext, find};
use infokiosk_server::panes::weather::{
    Data, FORECAST_API, PLACES_API, Settings, WARNINGS_API, Weather,
};
use jiff::civil::date;
use jiff::tz::TimeZone;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn json(name: &str) -> ResponseTemplate {
    let path = format!(
        "{}/tests/fixtures/weather/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    ResponseTemplate::new(200)
        .insert_header("content-type", "application/json")
        .set_body_string(std::fs::read_to_string(path).unwrap())
}

fn zone() -> TimeZone {
    TimeZone::get("Europe/Berlin").unwrap()
}

/// Berlin time on December 2026
fn ctx(day: i8, hour: i8, minute: i8, language: Language) -> ViewContext {
    ViewContext {
        now: date(2026, 12, day)
            .at(hour, minute, 0, 0)
            .to_zoned_datetime(zone())
            .unwrap()
            .timestamp(),
        locale: Locale::new(language, zone()),
    }
}

fn settings() -> Settings {
    toml::from_str(r#"place = { id = "52.52000,13.40500", name = "Alexanderplatz, Berlin" }"#)
        .unwrap()
}

async fn server(alerts: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/forecast"))
        .and(query_param("latitude", "52.52"))
        .and(query_param("longitude", "13.405"))
        .and(query_param("timeformat", "unixtime"))
        .respond_with(json("forecast"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/alerts"))
        .and(query_param("lat", "52.52"))
        .respond_with(alerts)
        .mount(&server)
        .await;
    server
}

fn client(server: &MockServer) -> HttpClient {
    let to = format!("{}/", server.uri());
    HttpClient::new(Duration::ZERO)
        .redirect(FORECAST_API, &to)
        .redirect(WARNINGS_API, &to)
        .redirect(PLACES_API, &to)
}

async fn fetched() -> Data {
    let server = server(json("alerts")).await;
    Weather::fetch(&settings(), &Nothing {}, &client(&server))
        .await
        .unwrap()
}

fn weather(layout: Layout) -> WeatherView {
    match layout {
        Layout::Weather(weather) => *weather,
        other => panic!("not weather: {other:?}"),
    }
}

/// Monday, 7 December, 21:50
async fn shown(language: Language) -> WeatherView {
    weather(Weather::view(
        &settings(),
        &fetched().await,
        &ctx(7, 21, 50, language),
    ))
}

#[tokio::test]
async fn the_weather_now() {
    let view = shown(Language::De).await;
    assert_eq!(view.place, "Alexanderplatz, Berlin");
    let now = &view.now;
    assert_eq!(
        (now.icon, now.condition.as_str()),
        (WeatherIcon::Overcast, "Bedeckt")
    );
    assert_eq!(
        (now.temperature.as_str(), now.feels_like.as_str()),
        ("2°", "gefühlt −2°")
    );
    assert_eq!(
        (now.wind.as_str(), now.wind_direction, now.gusts.as_str()),
        ("12 km/h", Some(254), "Böen 27 km/h")
    );
    assert_eq!(
        [
            &now.humidity,
            &now.pressure,
            &now.cloud_cover,
            &now.precipitation
        ],
        ["94 %", "1034 hPa", "100 %", ""]
    );
    assert_eq!(
        (now.sunrise.as_str(), now.sunset.as_str()),
        ("08:02", "15:52")
    );
}

#[tokio::test]
async fn the_next_24_hours_from_the_current_one() {
    let view = shown(Language::De).await;
    assert_eq!(view.hours.len(), 24);
    let first = &view.hours[0];
    assert_eq!(
        (first.time.as_str(), first.temperature.as_str(), first.icon),
        ("21:00", "1°", WeatherIcon::Overcast)
    );
    let rain = view.hours.iter().find(|h| h.time == "05:00").unwrap();
    assert_eq!(
        (
            rain.precipitation.as_str(),
            rain.probability.as_str(),
            rain.icon
        ),
        ("1,2 mm", "78 %", WeatherIcon::Rain)
    );
    assert_eq!(view.hours[23].time, "20:00");

    // the next morning starts later
    let later = weather(Weather::view(
        &settings(),
        &fetched().await,
        &ctx(8, 10, 5, Language::De),
    ));
    assert_eq!(later.hours[0].time, "10:00");
    assert_eq!(later.hours.len(), 24);
}

#[tokio::test]
async fn a_week_from_today() {
    let view = shown(Language::De).await;
    let labels: Vec<_> = view.days.iter().map(|d| d.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Heute", "Morgen", "Mi. 9.", "Do. 10.", "Fr. 11.", "Sa. 12.", "So. 13."
        ]
    );
    assert!(view.days[0].today && !view.days[1].today);
    let icons: Vec<_> = view.days.iter().map(|d| d.icon).collect();
    assert_eq!(
        icons,
        [
            WeatherIcon::Snow,
            WeatherIcon::Rain,
            WeatherIcon::ShowersDay,
            WeatherIcon::Rain,
            WeatherIcon::SnowShowersDay,
            WeatherIcon::Overcast,
            WeatherIcon::Overcast,
        ]
    );
    let today = &view.days[0];
    assert_eq!(
        (
            today.max.as_str(),
            today.min.as_str(),
            today.precipitation.as_str()
        ),
        ("2°", "−1°", "")
    );
    let tuesday = &view.days[1];
    assert_eq!(
        (
            tuesday.condition.as_str(),
            tuesday.precipitation.as_str(),
            tuesday.probability.as_str(),
            tuesday.wind.as_str(),
            tuesday.wind_direction,
        ),
        ("Leichter Regen", "3,8 mm", "100 %", "17 km/h", Some(282))
    );
    assert_eq!(
        (tuesday.sunrise.as_str(), tuesday.sunset.as_str()),
        ("08:03", "15:52")
    );
    assert_eq!(tuesday.detail.title, "Di., 8. Dezember");
    assert_eq!(
        tuesday.detail.lines,
        [
            "Leichter Regen",
            "Höchstens 6°, mindestens 1°",
            "Niederschlag 3,8 mm, Wahrscheinlichkeit 100 %",
            "Wind aus West bis 17 km/h, Böen bis 37 km/h",
            "Sonnenschein 3,3 Std.",
            "UV-Index 1",
            "Sonnenaufgang 08:03, Sonnenuntergang 15:52",
        ]
    );

    // from Tuesday on, with only six days left
    let later = weather(Weather::view(
        &settings(),
        &fetched().await,
        &ctx(8, 10, 5, Language::En),
    ));
    let labels: Vec<_> = later.days.iter().map(|d| d.label.as_str()).collect();
    assert_eq!(
        labels,
        ["Today", "Tomorrow", "Thu 10", "Fri 11", "Sat 12", "Sun 13"]
    );
    assert_eq!(later.days[0].precipitation, "3.8 mm");
}

#[tokio::test]
async fn warnings_in_force_or_announced_the_most_severe_first() {
    let view = shown(Language::De).await;
    // the fog has passed
    let warnings: Vec<_> = view
        .warnings
        .iter()
        .map(|w| (w.severity, w.title.as_str(), w.time.as_str()))
        .collect();
    assert_eq!(
        warnings,
        [
            (
                WarningSeverity::Severe,
                "VORABINFORMATION UNWETTER vor GLATTEIS",
                "morgen, 08:00 bis Mi., 9. Dezember, 00:00"
            ),
            (
                WarningSeverity::Moderate,
                "Amtliche WARNUNG vor MARKANTER GLÄTTE",
                ""
            ),
            (
                WarningSeverity::Minor,
                "Amtliche WARNUNG vor FROST",
                "bis morgen, 10:00"
            ),
        ]
    );
    let detail = &view.warnings[0].detail;
    assert_eq!(detail.title, "VORABINFORMATION UNWETTER vor GLATTEIS");
    assert_eq!(detail.lines[1], "");
    assert!(detail.lines[2].starts_with("In den Morgenstunden des Dienstags"));
    assert!(
        detail
            .lines
            .iter()
            .any(|l| l.starts_with("Hilfestellung unter"))
    );

    let english = shown(Language::En).await;
    assert_eq!(
        english.warnings[0].title,
        "Official SEVERE WEATHER WATCH for BLACK ICE"
    );
}

#[tokio::test]
async fn no_warnings_outside_germany() {
    let not_covered = ResponseTemplate::new(404)
        .set_body_string(r#"{"detail":"Requested position is not covered by the DWD"}"#);
    let server = server(not_covered).await;
    let data = Weather::fetch(&settings(), &Nothing {}, &client(&server))
        .await
        .unwrap();
    assert!(data.warnings.is_empty());
    assert_eq!(data.days.len(), 7);
}

#[tokio::test]
async fn failing_sources_fail_the_fetch() {
    let server = server(ResponseTemplate::new(503)).await;
    assert_eq!(
        Weather::fetch(&settings(), &Nothing {}, &client(&server))
            .await
            .unwrap_err(),
        FetchError::Status(503)
    );

    let server = MockServer::start().await;
    Mock::given(path("/v1/forecast"))
        .respond_with(ResponseTemplate::new(429))
        .mount(&server)
        .await;
    assert_eq!(
        Weather::fetch(&settings(), &Nothing {}, &client(&server))
            .await
            .unwrap_err(),
        FetchError::Status(429)
    );
}

#[tokio::test]
async fn finds_places_and_addresses() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/"))
        .and(query_param("q", "Alexanderplatz"))
        .respond_with(json("places"))
        .mount(&server)
        .await;
    let found = Weather::search("place", " Alexanderplatz ", &client(&server))
        .await
        .unwrap();
    let found: Vec<_> = found
        .iter()
        .map(|r| format!("{} | {} | {}", r.id, r.name, r.detail))
        .collect();
    assert_eq!(
        found,
        [
            "52.52198,13.41364 | Alexanderplatz, Berlin | Mitte, Deutschland",
            "52.52157,13.41128 | Alexanderplatz, 10179 Berlin | Mitte, Deutschland",
            "47.89355,7.61997 | Alexanderplatz, 79427 Eschbach | Baden-Württemberg, Deutschland",
        ]
    );
    assert!(
        Weather::search("place", " ", &client(&server))
            .await
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_place_is_picked_from_the_search() {
    let weather = find("weather").unwrap();
    let errors = |text: &str| {
        weather
            .validate_settings(&toml::from_str(text).unwrap())
            .into_iter()
            .map(|(field, _)| field)
            .collect::<Vec<_>>()
    };
    assert!(errors(r#"place = { id = "52.52,13.405", name = "Berlin" }"#).is_empty());
    assert_eq!(errors(""), ["place"]);
    assert_eq!(
        errors(r#"place = { id = "Berlin", name = "Berlin" }"#),
        ["place"]
    );
    assert_eq!(
        errors(r#"place = { id = "95,13", name = "Berlin" }"#),
        ["place"]
    );
}
