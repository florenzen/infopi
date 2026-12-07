// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The WebUntis pane against a mock server that answers with responses recorded from a
//! real school in December 2026.

use infokiosk_protocol::{
    Language, Layout, LessonState, Timetable, TimetableLesson, TimetableWeek,
};
use infokiosk_server::http::HttpClient;
use infokiosk_server::locale::Locale;
use infokiosk_server::pane::{FetchError, PaneType, ViewContext};
use infokiosk_server::panes::webuntis::{Data, Holiday, Secrets, Settings, WebUntis};
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use std::time::Duration;
use wiremock::matchers::{body_partial_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PASSWORD: &str = "correct horse";
const SESSION: &str = "0123456789ABCDEF0123456789ABCDEF";
const CLASS: u64 = 538;
const WEEKLY: &str = "/WebUntis/api/public/timetable/weekly/data";

fn fixture(name: &str) -> Value {
    let path = format!(
        "{}/tests/fixtures/webuntis/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn reply(result: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"jsonrpc": "2.0", "id": "1", "result": result}))
}

fn rpc_error(code: i64, message: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "jsonrpc": "2.0", "id": "1", "error": {"code": code, "message": message}
    }))
}

/// a JSON-RPC call to the school, after the login only with the session cookie
fn call(name: &str, logged_in: bool) -> wiremock::MockBuilder {
    let builder = Mock::given(method("POST"))
        .and(path("/WebUntis/jsonrpc.do"))
        .and(query_param("school", "test-school"))
        .and(body_partial_json(json!({"method": name})));
    if logged_in {
        builder.and(header("cookie", format!("JSESSIONID={SESSION}")))
    } else {
        builder
    }
}

async fn school() -> MockServer {
    let server = MockServer::start().await;
    call("authenticate", false)
        .and(body_partial_json(
            json!({"params": {"user": "8m3", "password": PASSWORD}}),
        ))
        .respond_with(reply(json!({
            "sessionId": SESSION, "personType": 5, "personId": 1, "klasseId": CLASS
        })))
        .expect(1)
        .mount(&server)
        .await;
    call("authenticate", false)
        .respond_with(rpc_error(-8504, "bad credentials"))
        .with_priority(10)
        .mount(&server)
        .await;
    for (name, file) in [
        ("getTimegridUnits", "timegrid"),
        ("getHolidays", "holidays"),
        ("getKlassen", "klassen"),
    ] {
        call(name, true)
            .respond_with(ResponseTemplate::new(200).set_body_json(fixture(file)))
            .mount(&server)
            .await;
    }
    call("getTimetable", true)
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("timetable")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(WEEKLY))
        .and(query_param("elementId", CLASS.to_string()))
        .and(header("cookie", format!("JSESSIONID={SESSION}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("weekly")))
        .mount(&server)
        .await;
    call("logout", true)
        .respond_with(reply(Value::Null))
        .expect(1)
        .mount(&server)
        .await;
    server
}

fn settings(server: &MockServer, class: Option<&str>) -> Settings {
    Settings {
        server: server.uri(),
        school: "test-school".into(),
        username: "8m3".into(),
        class: class.map(str::to_owned),
    }
}

fn secrets(password: &str) -> Secrets {
    Secrets {
        password: Some(password.into()),
    }
}

async fn fetch(server: &MockServer, class: Option<&str>) -> Result<Data, FetchError> {
    WebUntis::fetch(
        &settings(server, class),
        &secrets(PASSWORD),
        &HttpClient::new(Duration::ZERO),
    )
    .await
}

fn ctx(language: Language, now: &str) -> ViewContext {
    ViewContext {
        locale: Locale::new(language, TimeZone::get("Europe/Berlin").unwrap()),
        now: now.parse().unwrap(),
    }
}

fn timetable(data: &Data, language: Language, now: &str) -> Timetable {
    let unused = Settings {
        server: String::new(),
        school: String::new(),
        username: String::new(),
        class: None,
    };
    match WebUntis::view(&unused, data, &ctx(language, now)) {
        Layout::Timetable(table) => table,
        other => panic!("not a timetable: {other:?}"),
    }
}

/// the week shown first
fn week(data: &Data, language: Language, now: &str) -> TimetableWeek {
    let mut table = timetable(data, language, now);
    table.weeks.remove(table.current as usize)
}

/// the lessons in a day's cell, by lane
fn at<'a>(table: &'a TimetableWeek, day: u32, period: &str) -> Vec<&'a TimetableLesson> {
    let row = table
        .periods
        .iter()
        .position(|p| p.label == period)
        .unwrap();
    let row = u32::try_from(row).unwrap();
    let mut lessons: Vec<_> = table
        .lessons
        .iter()
        .filter(|l| l.day == day && l.period <= row && row < l.period + l.span)
        .collect();
    lessons.sort_by_key(|l| l.lane);
    lessons
}

#[tokio::test]
async fn reads_the_class_timetable_of_the_login() {
    let server = school().await;
    let data = fetch(&server, None).await.unwrap();

    assert_eq!(data.lessons.len(), 96);
    assert_eq!(data.periods.len(), 11);
    assert_eq!(data.periods[1].name, "1");
    assert!(data.holidays.iter().all(|h| h.name != "Ferien1"));

    let requests = server.received_requests().await.unwrap();
    let timetable = requests
        .iter()
        .map(|r| serde_json::from_slice::<Value>(&r.body).unwrap())
        .find(|body| body["method"] == "getTimetable")
        .unwrap();
    assert_eq!(timetable["params"]["options"]["element"]["id"], CLASS);
    // only the login carries the password
    let with_password = requests
        .iter()
        .filter(|r| String::from_utf8_lossy(&r.body).contains(PASSWORD))
        .count();
    assert_eq!(with_password, 1);
}

#[tokio::test]
async fn a_configured_class_is_looked_up_by_name() {
    let server = school().await;
    fetch(&server, Some("9B")).await.unwrap();
    let requests = server.received_requests().await.unwrap();
    let timetable = requests
        .iter()
        .map(|r| serde_json::from_slice::<Value>(&r.body).unwrap())
        .find(|body| body["method"] == "getTimetable")
        .unwrap();
    assert_eq!(timetable["params"]["options"]["element"]["id"], 544);

    let server = school().await;
    let error = fetch(&server, Some("13x")).await.unwrap_err();
    assert!(matches!(error, FetchError::Refused(_)), "{error:?}");
}

#[tokio::test]
async fn a_wrong_password_is_refused_without_a_session() {
    let server = MockServer::start().await;
    call("authenticate", false)
        .respond_with(rpc_error(-8504, "bad credentials"))
        .mount(&server)
        .await;
    let error = WebUntis::fetch(
        &settings(&server, None),
        &secrets("wrong"),
        &HttpClient::new(Duration::ZERO),
    )
    .await
    .unwrap_err();
    assert_eq!(
        error,
        FetchError::Refused("authenticate: bad credentials (-8504)".into())
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn shows_the_week_like_untis() {
    let server = school().await;
    let data = fetch(&server, None).await.unwrap();
    // Wednesday, 2 December, 10:00 in Berlin
    let table = week(&data, Language::De, "2026-12-02T09:00:00Z");

    let days: Vec<_> = table.days.iter().map(|d| d.label.as_str()).collect();
    assert_eq!(
        days,
        [
            "Mo., 30. November",
            "Di., 1. Dezember",
            "Mi., 2. Dezember",
            "Do., 3. Dezember",
            "Fr., 4. Dezember"
        ]
    );
    let today: Vec<_> = table.days.iter().map(|d| d.today).collect();
    assert_eq!(today, [false, false, true, false, false]);
    assert_eq!(table.periods[0].label, "0");
    assert_eq!(table.periods[0].time, "07:10");

    // a double period with a note is one block
    let math = at(&table, 0, "1");
    assert_eq!(math.len(), 1);
    assert_eq!((math[0].subject.as_str(), math[0].span), ("ma", 2));
    assert!(math[0].note);
    assert_eq!(math[0].teacher, "T1");
    assert_eq!(math[0].detail.title, "Mathematik");
    assert_eq!(
        math[0].detail.lines,
        [
            "Mo., 30. November, 1.–2. Stunde (08:00–09:35)",
            "Raum 212 (Klassenraum)",
            "Lehrkraft T1",
            "2. Klassenarbeit: Terme und Gleichungen",
            "--> Der Taschenrechner ist erlaubt!",
        ]
    );

    // groups at the same time sit side by side
    let groups = at(&table, 2, "3");
    let subjects: Vec<_> = groups.iter().map(|l| l.subject.as_str()).collect();
    assert_eq!(subjects, ["V", "f", "l"]);
    assert!(groups.iter().all(|l| l.lanes == 3));
    assert_eq!(groups[0].state, LessonState::Changed);
    assert_eq!(groups[1].state, LessonState::Cancelled);
    assert!(groups[1].detail.lines.contains(&"Entfällt".to_owned()));
    // Latin moved rooms
    assert_eq!(groups[2].state, LessonState::Changed);
    assert!(
        groups[2]
            .detail
            .lines
            .contains(&"Raum 13 (Klassenraum 13) statt 09".to_owned())
    );

    let moved = at(&table, 2, "7");
    let changed = moved
        .iter()
        .find(|l| l.room == "12")
        .expect("a lesson moved to room 12");
    assert!(
        changed
            .detail
            .lines
            .contains(&"Raum 12 (Klassenraum 12) statt 212".to_owned()),
        "{:?}",
        changed.detail.lines
    );
}

#[tokio::test]
async fn a_substitute_teacher_is_named_with_the_planned_one() {
    let server = school().await;
    let data = fetch(&server, None).await.unwrap();
    let table = week(&data, Language::De, "2026-12-02T09:00:00Z");
    let sport = at(&table, 1, "4");
    let girls = sport.iter().find(|l| l.subject == "sp-m").unwrap();
    assert_eq!(girls.teacher, "T17");
    assert_eq!(girls.state, LessonState::Changed);
    assert!(
        girls
            .detail
            .lines
            .contains(&"Lehrkraft T17 statt T8".to_owned())
    );
}

#[tokio::test]
async fn without_the_weekly_view_there_are_no_teachers() {
    let server = school().await;
    // the web app's endpoint fails, the official API works
    Mock::given(path(WEEKLY))
        .respond_with(ResponseTemplate::new(500))
        .with_priority(1)
        .mount(&server)
        .await;
    let data = fetch(&server, None).await.unwrap();
    assert_eq!(data.lessons.len(), 96);
    assert!(data.lessons.iter().all(|l| l.teachers.is_empty()));
    let weekly_requests = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == WEEKLY)
        .count();
    assert_eq!(weekly_requests, 1, "gives up after the first failure");
}

#[tokio::test]
async fn pages_through_four_weeks_around_the_current_one() {
    let server = school().await;
    let data = fetch(&server, None).await.unwrap();
    let mondays = |table: &Timetable| {
        table
            .weeks
            .iter()
            .map(|w| w.days[0].label.clone())
            .collect::<Vec<_>>()
    };

    let table = timetable(&data, Language::En, "2026-12-02T09:00:00Z");
    assert_eq!(
        mondays(&table),
        [
            "Mon, 23 November",
            "Mon, 30 November",
            "Mon, 7 December",
            "Mon, 14 December"
        ]
    );
    assert_eq!(table.current, 1);
    // the recorded data ends on 11 December
    assert!(!table.weeks[2].lessons.is_empty());
    assert!(table.weeks[3].lessons.is_empty());

    // on weekends the next week is the current one
    let table = timetable(&data, Language::En, "2026-12-05T12:00:00Z");
    assert_eq!(table.current, 1);
    assert_eq!(table.weeks[1].days[0].label, "Mon, 7 December");
    assert!(table.weeks.iter().flat_map(|w| &w.days).all(|d| !d.today));
}

#[test]
fn holidays_are_named_in_their_days() {
    let data = Data {
        periods: Vec::new(),
        holidays: vec![Holiday {
            name: "Weihnachtsferien".into(),
            first: "2026-12-23".parse().unwrap(),
            last: "2027-01-03".parse().unwrap(),
        }],
        lessons: Vec::new(),
    };
    let table = week(&data, Language::De, "2026-12-22T09:00:00Z");
    let notes: Vec<_> = table.days.iter().map(|d| d.note.as_deref()).collect();
    assert_eq!(
        notes,
        [
            None,
            None,
            Some("Weihnachtsferien"),
            Some("Weihnachtsferien"),
            Some("Weihnachtsferien")
        ]
    );
    assert!(table.lessons.is_empty());
}
