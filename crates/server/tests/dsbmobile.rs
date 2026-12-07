// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The DSBmobile pane against a mock server with Untis pages recorded from a real school
//! in December 2026, with the school and teachers anonymized.

use std::time::Duration;

use infokiosk_protocol::{Language, Layout, TextLine};
use infokiosk_server::http::HttpClient;
use infokiosk_server::locale::Locale;
use infokiosk_server::pane::{FetchError, PaneType, ViewContext};
use infokiosk_server::panes::dsbmobile::{Data, Day, DsbMobile, Entry, Secrets, Settings};
use jiff::civil::date;
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PASSWORD: &str = "correct horse";
const TOKEN: &str = "0b1c2d3e-4f50-6172-8394-a5b6c7d8e9f0";
const PAGES: [&str; 4] = [
    "subst_001.htm",
    "subst_002.htm",
    "subst_003.htm",
    "subst_004.htm",
];

fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/dsbmobile/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(path).unwrap()
}

/// the plan list as the API sends it, one child per page
fn timetables(server: &MockServer, pages: &[&str]) -> Value {
    let childs: Vec<Value> = pages
        .iter()
        .enumerate()
        .map(|(i, page)| {
            json!({
                "Id": format!("plan_{i}"),
                "Date": "04.12.2026 17:21",
                "Title": "subst_001",
                "Detail": format!("{}/Data/{TOKEN}/plan/{page}?639320052208769521", server.uri()),
                "Tags": "",
                "ConType": 6,
                "Prio": 0,
                "Index": i,
                "Childs": [],
                "Preview": format!("{TOKEN}/plan/preview.png"),
            })
        })
        .collect();
    json!([{
        "Id": "plan",
        "Date": "04.12.2026 17:21",
        "Title": "DSBmobile_Schueler - subst_001",
        "Detail": "",
        "Tags": "",
        "ConType": 2,
        "Prio": 0,
        "Index": 0,
        "Childs": childs,
        "Preview": "",
    }])
}

async fn school(pages: &[&str]) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/authid"))
        .and(query_param("user", "123456"))
        .and(query_param("password", PASSWORD))
        .respond_with(ResponseTemplate::new(200).set_body_json(TOKEN))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/authid"))
        .respond_with(ResponseTemplate::new(200).set_body_json(""))
        .with_priority(10)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/dsbtimetables"))
        .and(query_param("authid", TOKEN))
        .respond_with(ResponseTemplate::new(200).set_body_json(timetables(&server, pages)))
        .mount(&server)
        .await;
    for page in PAGES {
        Mock::given(method("GET"))
            .and(path(format!("/Data/{TOKEN}/plan/{page}")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(fixture(page), "text/html")
                    .insert_header("content-type", "text/html"),
            )
            .mount(&server)
            .await;
    }
    server
}

fn settings(server: &MockServer, classes: &[&str]) -> Settings {
    Settings {
        username: "123456".into(),
        classes: classes.iter().map(|&c| c.to_owned()).collect(),
        api: Some(format!("{}/", server.uri())),
    }
}

async fn fetch(server: &MockServer, password: &str) -> Result<Data, FetchError> {
    DsbMobile::fetch(
        &settings(server, &["5A"]),
        &Secrets {
            password: Some(password.into()),
        },
        &HttpClient::new(Duration::ZERO),
    )
    .await
}

fn lines(classes: &[&str], data: &Data, language: Language, now: &str) -> Vec<TextLine> {
    let settings = Settings {
        username: String::new(),
        classes: classes.iter().map(|&c| c.to_owned()).collect(),
        api: None,
    };
    let ctx = ViewContext {
        locale: Locale::new(language, TimeZone::get("Europe/Berlin").unwrap()),
        now: now.parse().unwrap(),
    };
    match DsbMobile::view(&settings, data, &ctx) {
        Layout::Text { lines } => lines,
        other => panic!("not text: {other:?}"),
    }
}

fn texts(lines: &[TextLine]) -> Vec<&str> {
    lines.iter().map(|line| line.text.as_str()).collect()
}

const FRIDAY_MORNING: &str = "2026-12-04T07:00:00Z";

#[tokio::test]
async fn reads_all_pages_and_joins_them_by_day() {
    let server = school(&PAGES).await;
    let data = fetch(&server, PASSWORD).await.unwrap();

    let days: Vec<_> = data
        .days
        .iter()
        .map(|day| (day.date, day.entries.len()))
        .collect();
    assert_eq!(
        days,
        [
            (date(2026, 12, 4), 41),
            (date(2026, 12, 7), 16),
            (date(2026, 12, 8), 22)
        ]
    );
    assert_eq!(
        data.days[0].entries[0],
        Entry {
            group: "5A".into(),
            period: "6 - 7".into(),
            teacher: "---".into(),
            subject: "---".into(),
            original_subject: "ENR".into(),
            room: "---".into(),
            original_room: "A-115".into(),
            text: "entfällt LAA".into(),
        }
    );
    // the second page of Friday continues the last class of the first one
    let friday = &data.days[0].entries;
    assert_eq!(friday[32].group, "12. Jg 12. Klasse");
}

#[tokio::test]
async fn shows_the_changes_of_the_class_from_today_on() {
    let server = school(&PAGES).await;
    let data = fetch(&server, PASSWORD).await.unwrap();

    let friday = lines(&["5A"], &data, Language::De, FRIDAY_MORNING);
    assert_eq!(
        texts(&friday),
        [
            "Fr., 4. Dezember, 6.–7. Stunde: ENR entfällt LAA",
            "Mo., 7. Dezember: keine Änderungen",
            "Di., 8. Dezember: keine Änderungen",
        ]
    );
    let detail = friday[0].detail.as_ref().unwrap();
    assert_eq!(detail.title, "ENR");
    assert_eq!(
        detail.lines,
        [
            "Fr., 4. Dezember, 6.–7. Stunde",
            "Klasse 5A",
            "entfällt LAA"
        ]
    );

    let monday = lines(&["5a"], &data, Language::En, "2026-12-07T07:00:00Z");
    assert_eq!(
        texts(&monday),
        ["Mon, 7 December: no changes", "Tue, 8 December: no changes"]
    );

    let later = lines(&["5A"], &data, Language::De, "2026-12-09T07:00:00Z");
    assert_eq!(texts(&later), ["Kein Vertretungsplan veröffentlicht"]);
}

#[tokio::test]
async fn describes_substitutions_room_changes_and_moved_lessons() {
    let server = school(&PAGES).await;
    let data = fetch(&server, PASSWORD).await.unwrap();

    assert_eq!(
        texts(&lines(&["6B"], &data, Language::De, FRIDAY_MORNING))[..3],
        [
            "Fr., 4. Dezember, 1. Stunde: MA entfällt, Aufenthalt in der Schulstation möglich",
            "Fr., 4. Dezember, 2. Stunde: MA Vertretung LAB",
            "Fr., 4. Dezember, 6.–7. Stunde: ENR entfällt LAA",
        ]
    );
    assert_eq!(
        texts(&lines(&["7C"], &data, Language::En, FRIDAY_MORNING))[..3],
        [
            "Fri, 4 December, period 1: ETH cancelled, verlegt",
            "Fri, 4 December, period 4: ETH instead of F, substitute LAC, statt 1. Stunde",
            "Fri, 4 December, period 5: F substitute LAD",
        ]
    );
}

#[tokio::test]
async fn sections_like_dal_are_shown_only_when_configured() {
    let server = school(&PAGES).await;
    let data = fetch(&server, PASSWORD).await.unwrap();

    let without = lines(&["5A"], &data, Language::De, FRIDAY_MORNING);
    assert!(texts(&without).iter().all(|t| !t.contains("DAL")));

    let with = lines(&["5A", "DAL"], &data, Language::De, FRIDAY_MORNING);
    let with = texts(&with);
    assert_eq!(
        with[0],
        "Fr., 4. Dezember, 6.–7. Stunde: 5A ENR entfällt LAA"
    );
    assert_eq!(
        with[1],
        "Fr., 4. Dezember, 3. Stunde: dal DAL Raum A207 statt A111, Vertretung LAD"
    );
    assert_eq!(with.len(), 1 + 3 + 2 + 3);
}

#[test]
fn class_headings_match_by_name_not_by_prefix() {
    let entry = |group: &str| Entry {
        group: group.into(),
        period: "3".into(),
        teacher: "---".into(),
        subject: "---".into(),
        original_subject: "MA".into(),
        room: "---".into(),
        original_room: "A1".into(),
        text: String::new(),
    };
    let data = Data {
        days: vec![Day {
            date: date(2026, 12, 4),
            entries: ["05A", "5A, 5B", "15A", "5AB", "5"]
                .into_iter()
                .map(entry)
                .collect(),
        }],
    };
    let shown = lines(&["5A"], &data, Language::En, FRIDAY_MORNING);
    assert_eq!(shown.len(), 2);
    assert!(
        shown
            .iter()
            .all(|line| line.text == "Fri, 4 December, period 3: MA cancelled")
    );
}

#[tokio::test]
async fn a_wrong_password_is_refused() {
    let server = school(&PAGES).await;
    let error = fetch(&server, "wrong").await.unwrap_err();
    assert_eq!(error, FetchError::Refused("login refused".into()));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_missing_page_is_an_error_not_a_day_without_changes() {
    let server = school(&["subst_001.htm", "subst_003.htm"]).await;
    let error = fetch(&server, PASSWORD).await.unwrap_err();
    assert_eq!(
        error,
        FetchError::InvalidData("pages missing on 2026-12-04".into())
    );
}

#[tokio::test]
async fn an_unknown_page_layout_is_an_error() {
    let server = school(&["other.htm"]).await;
    Mock::given(method("GET"))
        .and(path(format!("/Data/{TOKEN}/plan/other.htm")))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            "<html><body><div class=\"mon_title\">4.12.2026 Freitag</div>\
             <p>Vertretungen sind nicht freigegeben</p></body></html>",
        ))
        .mount(&server)
        .await;
    let error = fetch(&server, PASSWORD).await.unwrap_err();
    assert_eq!(error, FetchError::InvalidData("no table".into()));
}

#[tokio::test]
async fn no_published_plan_is_no_error() {
    let server = school(&[]).await;
    Mock::given(method("GET"))
        .and(path("/dsbtimetables"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .with_priority(1)
        .mount(&server)
        .await;
    let data = fetch(&server, PASSWORD).await.unwrap();
    assert!(data.days.is_empty());
    assert_eq!(
        texts(&lines(&["5A"], &data, Language::En, FRIDAY_MORNING)),
        ["No substitution plan published"]
    );
}

#[tokio::test]
async fn errors_leave_out_password_and_token() {
    let server = school(&PAGES).await;
    Mock::given(method("GET"))
        .and(path("/dsbtimetables"))
        .respond_with(ResponseTemplate::new(503))
        .with_priority(1)
        .mount(&server)
        .await;
    assert_eq!(
        fetch(&server, PASSWORD).await.unwrap_err(),
        FetchError::Status(503)
    );

    // nothing listens there
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap()
    };
    let settings = Settings {
        api: Some(format!("http://{closed}/")),
        ..settings(&server, &["5A"])
    };
    let error = DsbMobile::fetch(
        &settings,
        &Secrets {
            password: Some(PASSWORD.into()),
        },
        &HttpClient::new(Duration::ZERO),
    )
    .await
    .unwrap_err();
    let FetchError::Network(message) = &error else {
        panic!("not a network error: {error:?}");
    };
    assert!(!message.contains("horse"), "{message}");
    assert!(!message.contains("authid"), "{message}");
}
