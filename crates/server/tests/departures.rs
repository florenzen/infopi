// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The departures pane against a mock server with answers shaped like those of
//! v6.bvg.transport.rest, trimmed to a few departures at a made-up stop.

use std::time::Duration;

use infokiosk_protocol::{Departure, Departures as DeparturesView, Language, Layout, Product};
use infokiosk_server::http::HttpClient;
use infokiosk_server::locale::Locale;
use infokiosk_server::pane::{FetchError, Nothing, PaneType, ViewContext, find};
use infokiosk_server::panes::departures::{API, Departures, Settings};
use jiff::Timestamp;
use jiff::civil::date;
use jiff::tz::TimeZone;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const STOP_PATH: &str = "/stops/900000001/departures";

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/tests/fixtures/departures/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).unwrap()
}

fn json(name: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "application/json")
        .set_body_string(fixture(name))
}

fn zone() -> TimeZone {
    TimeZone::get("Europe/Berlin").unwrap()
}

/// Sunday, 6 December 2026, 16:18:30 in Berlin
fn ctx() -> ViewContext {
    ViewContext {
        now: date(2026, 12, 6)
            .at(16, 18, 30, 0)
            .to_zoned_datetime(zone())
            .unwrap()
            .timestamp(),
        locale: Locale::new(Language::De, zone()),
    }
}

fn settings(extra: &str) -> Settings {
    toml::from_str(&format!(
        "stop = {{ id = \"900000001\", name = \"S+U Musterplatz (Berlin)\" }}\n{extra}"
    ))
    .unwrap()
}

async fn server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(STOP_PATH))
        .and(query_param("language", "de"))
        .respond_with(json("departures"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/stops/900000001"))
        .and(query_param("linesOfStops", "true"))
        .respond_with(json("stop"))
        .mount(&server)
        .await;
    server
}

fn client(server: &MockServer) -> HttpClient {
    HttpClient::new(Duration::ZERO).redirect(API, &format!("{}/", server.uri()))
}

fn departures(layout: Layout) -> DeparturesView {
    match layout {
        Layout::Departures(departures) => *departures,
        other => panic!("not departures: {other:?}"),
    }
}

async fn shown(extra: &str) -> DeparturesView {
    let server = server().await;
    let settings = settings(extra);
    let data = Departures::fetch(&settings, &Nothing {}, &client(&server))
        .await
        .unwrap();
    departures(Departures::view(&settings, &data, &ctx()))
}

fn rows(view: &DeparturesView) -> Vec<String> {
    view.departures
        .iter()
        .map(|d| format!("{} {} {}", d.time, d.line, d.direction))
        .collect()
}

fn find_line<'a>(view: &'a DeparturesView, line: &str) -> &'a Departure {
    view.departures.iter().find(|d| d.line == line).unwrap()
}

#[tokio::test]
async fn lists_the_coming_departures_by_their_expected_time() {
    let view = shown("").await;
    assert_eq!(view.stop, "S+U Musterplatz");
    assert_eq!(view.from, "2026-12-06T16:18");
    // the 16:12 has left, one without a line is left out
    assert_eq!(
        rows(&view),
        [
            "16:19 300 Tiergarten, Philharmonie",
            "16:20 U2 U Pankow",
            "16:21 M5 S+U Hauptbahnhof",
            "16:35 S7 S Ahrensfelde Bhf",
            "16:40 U2 U Ruhleben",
        ]
    );
    let products: Vec<_> = view.departures.iter().map(|d| d.product).collect();
    assert_eq!(
        products,
        [
            Product::Bus,
            Product::Subway,
            Product::Tram,
            Product::Suburban,
            Product::Subway
        ]
    );
}

#[tokio::test]
async fn delays_cancellations_and_remarks() {
    let view = shown("").await;

    let tram = find_line(&view, "M5");
    assert_eq!(
        (tram.delay, tram.cancelled, tram.note),
        (Some(3), false, true)
    );
    assert_eq!(tram.platform, "Pos. 1");
    assert_eq!(tram.detail.title, "M5 → S+U Hauptbahnhof");
    assert_eq!(
        tram.detail.lines,
        [
            "Abfahrt 16:24 statt 16:21",
            "Steig 1",
            "",
            "Bauarbeiten",
            "Zwischen Hackescher Markt und Hauptbahnhof Ersatzverkehr mit Bussen. Fahrzeit +5 Min.",
        ]
    );

    let train = find_line(&view, "S7");
    assert_eq!((train.delay, train.cancelled), (None, true));
    assert_eq!(
        train.detail.lines,
        ["Fällt aus, geplant 16:35", "Gleis 3", "", "S7: Fällt aus"]
    );

    // half a minute late counts as on time, hints are left out
    let subway = find_line(&view, "U2");
    assert_eq!((subway.delay, subway.note), (Some(0), false));
    assert_eq!(subway.detail.lines, ["Abfahrt 16:20", "Gleis 2"]);
    let bus = find_line(&view, "300");
    assert_eq!(bus.delay, Some(0));
    assert!(!bus.note);
}

#[tokio::test]
async fn only_the_configured_lines_and_directions() {
    let lines = shown(r#"lines = ["u2", "M5"]"#).await;
    assert_eq!(
        rows(&lines),
        [
            "16:20 U2 U Pankow",
            "16:21 M5 S+U Hauptbahnhof",
            "16:40 U2 U Ruhleben"
        ]
    );
    let directions = shown(r#"directions = ["pankow", "Hauptbahnhof"]"#).await;
    assert_eq!(
        rows(&directions),
        ["16:20 U2 U Pankow", "16:21 M5 S+U Hauptbahnhof"]
    );
    let both = shown("lines = [\"U2\"]\ndirections = [\"Pankow\"]").await;
    assert_eq!(rows(&both), ["16:20 U2 U Pankow"]);
}

fn lines(view: &DeparturesView) -> Vec<String> {
    view.lines
        .iter()
        .map(|line| format!("{} {:?}", line.name, line.product))
        .collect()
}

#[tokio::test]
async fn the_lines_of_the_stop_as_on_its_signs() {
    // each once, a train's replacement bus counts as the train
    assert_eq!(
        lines(&shown("").await),
        [
            "S7 Suburban",
            "U2 Subway",
            "M5 Tram",
            "100 Bus",
            "300 Bus",
            "M48 Bus",
            "N2 Bus",
            "RE1 Regional"
        ]
    );
    assert_eq!(
        lines(&shown(r#"lines = ["u2", "300", "X9"]"#).await),
        ["U2 Subway", "300 Bus"]
    );
}

#[tokio::test]
async fn departures_from_another_time() {
    let server = server().await;
    let at: Timestamp = "2026-12-06T17:00:00Z".parse().unwrap();
    Mock::given(method("GET"))
        .and(path(STOP_PATH))
        .and(query_param("when", "2026-12-06T17:00:00Z"))
        .respond_with(json("later"))
        .with_priority(1)
        .mount(&server)
        .await;
    let settings = settings("");
    let data = Departures::fetch_at(&settings, &Nothing {}, &client(&server), at)
        .await
        .unwrap()
        .unwrap();
    let view = departures(Departures::view(&settings, &data, &ctx()));
    assert_eq!(view.from, "2026-12-06T18:00");
    assert_eq!(rows(&view), ["18:00 U2 U Pankow"]);
    assert_eq!(view.departures[0].delay, Some(2));
}

#[tokio::test]
async fn a_failing_source_fails_the_fetch() {
    let server = MockServer::start().await;
    Mock::given(path(STOP_PATH))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let settings = settings("");
    assert_eq!(
        Departures::fetch(&settings, &Nothing {}, &client(&server))
            .await
            .unwrap_err(),
        FetchError::Status(503)
    );
}

#[tokio::test]
async fn finds_stops_by_name() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/locations"))
        .and(query_param("query", "Muster"))
        .and(query_param("addresses", "false"))
        .respond_with(json("locations"))
        .mount(&server)
        .await;
    let found = Departures::search("stop", " Muster ", &client(&server))
        .await
        .unwrap();
    let found: Vec<_> = found
        .iter()
        .map(|r| format!("{} {} [{}]", r.id, r.name, r.detail))
        .collect();
    // addresses are left out
    assert_eq!(
        found,
        [
            "900000001 S+U Musterplatz (Berlin) [S U Tram Bus RE]",
            "900000002 Musterplatz/Ecke Beispielstr. (Berlin) [Bus]",
        ]
    );
    assert!(
        Departures::search("stop", "  ", &client(&server))
            .await
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_stop_is_picked_from_the_search() {
    let departures = find("departures").unwrap();
    let errors = |text: &str| {
        departures
            .validate_settings(&toml::from_str(text).unwrap())
            .into_iter()
            .map(|(field, _)| field)
            .collect::<Vec<_>>()
    };
    assert!(
        errors(
            "stop = { id = \"900000001\", name = \"Musterplatz\" }\nlines = [\"U2\"]\ndirections = []"
        )
        .is_empty()
    );
    assert_eq!(errors(""), ["stop"]);
    assert_eq!(errors("stop = \"900000001\""), ["stop"]);
    assert_eq!(errors("stop = { id = \"900000001\" }"), ["stop"]);
    assert_eq!(
        errors("stop = { id = \" \", name = \"Musterplatz\" }"),
        ["stop"]
    );
    assert_eq!(
        errors("stop = { id = \"1\", name = \"a\", city = \"b\" }"),
        ["stop"]
    );
}
