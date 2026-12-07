// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The calendar pane against a mock server with made-up ICS feeds, shaped like what
//! posteo.de and other providers serve.

use std::time::Duration;

use infokiosk_protocol::{
    Calendar as CalendarView, CalendarColor, CalendarEvent, Language, Layout,
};
use infokiosk_server::http::HttpClient;
use infokiosk_server::locale::Locale;
use infokiosk_server::pane::{FetchError, Nothing, PaneType, ViewContext, find};
use infokiosk_server::panes::calendar::{Calendar, Data, Settings};
use jiff::civil::date;
use jiff::tz::TimeZone;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/tests/fixtures/calendar/{name}.ics",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).unwrap()
}

async fn feeds() -> MockServer {
    let server = MockServer::start().await;
    for name in ["family", "school"] {
        Mock::given(method("GET"))
            .and(path(format!("/{name}.ics")))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/calendar")
                    .set_body_string(fixture(name)),
            )
            .mount(&server)
            .await;
    }
    server
}

fn settings(server: &MockServer) -> Settings {
    toml::from_str(&format!(
        r#"
[[calendars]]
name = "Familie"
url = "{0}/family.ics"
hide = ["privat"]

[[calendars]]
name = "Schule"
url = "{0}/school.ics"
color = "orange"
"#,
        server.uri()
    ))
    .unwrap()
}

/// Saturday, 5 December 2026, noon in Berlin
fn ctx() -> ViewContext {
    let zone = TimeZone::get("Europe/Berlin").unwrap();
    ViewContext {
        now: date(2026, 12, 5)
            .at(12, 0, 0, 0)
            .to_zoned_datetime(zone.clone())
            .unwrap()
            .timestamp(),
        locale: Locale::new(Language::De, zone),
    }
}

async fn fetched() -> (Settings, Data) {
    let server = feeds().await;
    let settings = settings(&server);
    let data = Calendar::fetch(&settings, &Nothing {}, &HttpClient::new(Duration::ZERO))
        .await
        .unwrap();
    (settings, data)
}

fn calendar(layout: Layout) -> CalendarView {
    match layout {
        Layout::Calendar(calendar) => *calendar,
        other => panic!("not a calendar: {other:?}"),
    }
}

async fn range(from: &str, to: &str) -> CalendarView {
    let (settings, data) = fetched().await;
    calendar(
        Calendar::view_range(
            &settings,
            &data,
            &ctx(),
            from.parse().unwrap(),
            to.parse().unwrap(),
        )
        .unwrap(),
    )
}

fn named<'a>(calendar: &'a CalendarView, title: &str) -> Vec<&'a CalendarEvent> {
    calendar
        .events
        .iter()
        .filter(|e| e.title == title)
        .collect()
}

fn starts(calendar: &CalendarView, title: &str) -> Vec<String> {
    named(calendar, title)
        .iter()
        .map(|e| format!("{} {}", e.start, e.end))
        .collect()
}

#[tokio::test]
async fn shows_the_months_around_today_from_all_calendars() {
    let (settings, data) = fetched().await;
    let view = calendar(Calendar::view(&settings, &data, &ctx()));
    assert_eq!(view.from, "2026-11-01");
    assert_eq!(view.to, "2027-03-01");
    assert_eq!(view.today, "2026-12-05");
    let names: Vec<_> = view
        .calendars
        .iter()
        .map(|c| (c.name.as_str(), c.color))
        .collect();
    assert_eq!(
        names,
        [
            ("Familie", CalendarColor::Blue),
            ("Schule", CalendarColor::Orange)
        ]
    );
    assert_eq!(view.labels.weekdays[0], "Mo.");
    assert_eq!(view.labels.weekdays[6], "So.");
    assert_eq!(view.labels.months[11], "Dezember");

    let parents_day = named(&view, "Elternsprechtag");
    assert_eq!(parents_day.len(), 1);
    assert_eq!(parents_day[0].calendar, 1);
    assert_eq!(parents_day[0].start, "2026-12-07T16:00");
    // sorted by day, all-day events first
    let all: Vec<_> = view.events.iter().map(|e| e.start.as_str()).collect();
    let mut sorted = all.clone();
    sorted.sort_by_key(|start| (&start[..10], start.len()));
    assert_eq!(all, sorted);
}

#[tokio::test]
async fn a_weekly_event_keeps_its_time_across_daylight_saving() {
    // summer time ends on 25 October
    let view = range("2026-10-01", "2026-11-01").await;
    assert_eq!(
        starts(&view, "Chor"),
        [
            "2026-10-07T18:00 2026-10-07T19:45",
            "2026-10-14T18:00 2026-10-14T19:45",
            "2026-10-21T18:00 2026-10-21T19:45",
            "2026-10-28T18:00 2026-10-28T19:45",
        ]
    );
}

#[tokio::test]
async fn moved_and_excluded_occurrences_replace_the_rule() {
    let view = range("2026-11-16", "2026-12-14").await;
    assert_eq!(
        starts(&view, "Chor"),
        [
            "2026-11-25T18:00 2026-11-25T19:45",
            "2026-12-09T18:00 2026-12-09T19:45",
        ]
    );
    assert_eq!(
        starts(&view, "Chor (verschoben)"),
        ["2026-11-19T19:30 2026-11-19T21:00"]
    );
}

#[tokio::test]
async fn rules_with_interval_duration_and_until() {
    let view = range("2026-11-01", "2027-01-01").await;
    assert_eq!(
        starts(&view, "Papiertonne"),
        [
            "2026-11-02T07:00 2026-11-02T08:00",
            "2026-11-30T07:00 2026-11-30T08:00",
            "2026-12-28T07:00 2026-12-28T08:00",
        ]
    );
    // UNTIL is the last start in UTC, which still counts
    assert_eq!(named(&view, "Schwimmkurs").len(), 4);
    assert_eq!(named(&view, "Schwimmkurs")[3].start, "2026-11-24T16:30");
}

#[tokio::test]
async fn hidden_and_cancelled_events_are_left_out() {
    let view = range("2026-12-01", "2027-01-01").await;
    assert!(named(&view, "Privat: Coaching").is_empty());
    assert!(named(&view, "Abgesagtes Treffen").is_empty());
}

#[tokio::test]
async fn all_day_events_have_dates() {
    let view = range("2026-12-01", "2027-01-01").await;
    let birthday = named(&view, "Geburtstag Max")[0];
    assert!(birthday.all_day);
    assert_eq!(
        (birthday.start.as_str(), birthday.end.as_str()),
        ("2026-12-05", "2026-12-06")
    );
    assert_eq!(birthday.detail.lines[0], "Sa., 5. Dezember");

    let visit = named(&view, "Besuch bei Oma")[0];
    assert_eq!(
        (visit.start.as_str(), visit.end.as_str()),
        ("2026-12-19", "2026-12-23")
    );
    assert_eq!(
        visit.detail.lines[0],
        "Sa., 19. Dezember – Di., 22. Dezember"
    );

    // overlapping the range is enough
    let view = range("2027-01-01", "2027-02-01").await;
    assert_eq!(named(&view, "Weihnachtsferien")[0].start, "2026-12-21");
}

#[tokio::test]
async fn details_have_time_place_calendar_and_description() {
    let view = range("2026-12-01", "2027-01-01").await;
    let dentist = named(&view, "Zahnarzt")[0];
    // given in UTC, shown in Berlin time
    assert_eq!(dentist.start, "2026-12-10T10:00");
    assert_eq!(
        dentist.detail.lines,
        [
            "Do., 10. Dezember, 10:00–11:00",
            "Praxis am Markt",
            "Kalender: Familie",
            "",
            "Bitte Versichertenkarte mitbringen, und 10 Minuten früher da sein.",
            "Telefon 030 123456",
        ]
    );

    let hike = named(&view, "Nachtwanderung")[0];
    assert_eq!(
        hike.detail.lines[0],
        "Fr., 11. Dezember, 22:00 – Sa., 12. Dezember, 02:00"
    );

    // the alarm's description is not the event's
    let choir = named(&view, "Chor")[0];
    assert_eq!(
        choir.detail.lines,
        [
            "Mi., 9. Dezember, 18:00–19:45",
            "Gemeindesaal, Kirchstraße 3",
            "Kalender: Familie",
        ]
    );
}

#[tokio::test]
async fn a_failing_feed_fails_the_fetch() {
    let server = feeds().await;
    Mock::given(path("/gone.ics"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(path("/page.html"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html></html>"))
        .mount(&server)
        .await;
    let client = HttpClient::new(Duration::ZERO);
    let fetch = |file: &str| {
        let settings: Settings = toml::from_str(&format!(
            "[[calendars]]\nname = \"a\"\nurl = \"{0}/family.ics\"\n\n[[calendars]]\nname = \"b\"\nurl = \"{0}/{file}\"\n",
            server.uri()
        ))
        .unwrap();
        let client = &client;
        async move { Calendar::fetch(&settings, &Nothing {}, client).await }
    };
    assert_eq!(
        fetch("gone.ics").await.unwrap_err(),
        FetchError::Status(404)
    );
    assert!(matches!(
        fetch("page.html").await.unwrap_err(),
        FetchError::InvalidData(_)
    ));
}

#[test]
fn each_calendar_is_checked() {
    let calendar = find("calendar").unwrap();
    let errors = |text: &str| {
        calendar
            .validate_settings(&toml::from_str(text).unwrap())
            .into_iter()
            .map(|(field, _)| field)
            .collect::<Vec<_>>()
    };
    let good = r#"
[[calendars]]
name = "Familie"
url = "https://example.org/a.ics"
hide = ["privat", "intern"]

[[calendars]]
name = "Schule"
url = "https://example.org/b.ics"
color = "teal"
"#;
    assert!(errors(good).is_empty());
    assert_eq!(errors(""), ["calendars"]);
    assert_eq!(errors("calendars = []"), ["calendars"]);
    assert_eq!(
        errors(r#"calendars = ["https://example.org/a.ics"]"#),
        ["calendars"]
    );
    assert_eq!(
        errors(
            r#"
[[calendars]]
name = "Familie"
url = "https://example.org/a.ics"

[[calendars]]
url = "webcal://example.org/b.ics"
color = "beige"
extra = 1
"#
        ),
        [
            "calendars.1.extra",
            "calendars.1.name",
            "calendars.1.url",
            "calendars.1.color",
        ]
    );
}
