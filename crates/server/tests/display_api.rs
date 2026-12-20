// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{EventReader, InfoPi, calendar_pane, clock_pane, config, feed, titles};
use infopi_protocol::{DisplayEvent, Layout, Snapshot, paths};
use infopi_server::config::set_value;
use infopi_server::display_api;
use infopi_server::panes::departures::API;
use infopi_server::token::{DisplayToken, TOKEN_FILE};
use reqwest::StatusCode;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

/// serves the display API on a free port, returns its base URL and the token
async fn serve(infopi: &InfoPi) -> (String, String) {
    let token = DisplayToken::load_or_create(infopi.dir.path()).unwrap();
    let text = fs::read_to_string(infopi.dir.path().join(TOKEN_FILE))
        .unwrap()
        .trim()
        .to_owned();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = display_api::router(infopi.feed(), Arc::new(token));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, text)
}

#[tokio::test]
async fn rejects_requests_without_the_right_token() {
    let infopi = InfoPi::start(&config(&clock_pane("clock")));
    let (base, token) = serve(&infopi).await;
    let client = reqwest::Client::new();

    for target in [paths::SNAPSHOT, paths::EVENTS] {
        let url = format!("{base}{target}");
        let response = client.get(&url).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{target}");
        assert_eq!(response.headers()["www-authenticate"], "Bearer");

        for wrong in [
            format!("Bearer {token}x"),
            format!("Bearer {}", &token[1..]),
            format!("bearer {token}"),
            format!("Basic {token}"),
            token.clone(),
            "Bearer ".to_owned(),
        ] {
            let response = client
                .get(&url)
                .header("authorization", &wrong)
                .send()
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                StatusCode::UNAUTHORIZED,
                "{target} with {wrong:?}"
            );
        }
    }
    let response = client
        .get(format!("{base}/api/v1/unknown"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        StatusCode::UNAUTHORIZED,
        "no hint which paths exist"
    );
}

#[tokio::test]
async fn serves_the_snapshot() {
    let infopi = InfoPi::start(&config(&clock_pane("clock")));
    let (base, token) = serve(&infopi).await;

    let response = reqwest::Client::new()
        .get(format!("{base}{}", paths::SNAPSHOT))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let snapshot: Snapshot = serde_json::from_str(&response.text().await.unwrap()).unwrap();
    snapshot.check_version().unwrap();
    assert_eq!(snapshot.pages[0].title, "Home");
    assert_eq!(snapshot.pages[0].panes[0].instance_id.0, "clock");
}

#[tokio::test]
async fn streams_the_snapshot_then_updates() {
    let server = MockServer::start().await;
    Mock::given(path("/later"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path("/later"))
        .respond_with(ResponseTemplate::new(200).set_body_string(feed("arrived")))
        .mount(&server)
        .await;
    let mut infopi = InfoPi::start(&config(&format!(
        "{}{}",
        clock_pane("clock"),
        calendar_pane("later", &format!("{}/later", server.uri()))
    )));
    let (base, token) = serve(&infopi).await;

    let response = reqwest::Client::new()
        .get(format!("{base}{}", paths::EVENTS))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    let mut events = EventReader::new(response);

    let DisplayEvent::LayoutChanged(first) = events.next().await else {
        panic!("the stream starts with the full snapshot");
    };
    assert_eq!(first.pages[0].panes.len(), 2);

    let event = events
        .next_matching(|e| matches!(e, DisplayEvent::PaneUpdated(p) if matches!(p.layout, Layout::Calendar(_)) && titles(p) == ["arrived"]))
        .await;
    let DisplayEvent::PaneUpdated(pane) = event else {
        unreachable!()
    };
    assert_eq!(pane.instance_id.0, "later");
    assert_eq!(pane.status.error_text, None);

    infopi
        .store
        .update(|doc| set_value(&mut doc["general"]["blank_timeout_seconds"], 600))
        .unwrap();
    let event = events
        .next_matching(|e| matches!(e, DisplayEvent::SettingsChanged(_)))
        .await;
    let DisplayEvent::SettingsChanged(settings) = event else {
        unreachable!()
    };
    assert_eq!(settings.blank_timeout_seconds, 600);

    infopi
        .store
        .update(|doc| set_value(&mut doc["pages"][0]["title"], "Flur"))
        .unwrap();
    let event = events
        .next_matching(|e| matches!(e, DisplayEvent::LayoutChanged(_)))
        .await;
    let DisplayEvent::LayoutChanged(snapshot) = event else {
        unreachable!()
    };
    assert_eq!(snapshot.pages[0].title, "Flur");
}

#[tokio::test]
async fn the_stream_ends_when_the_runtime_stops() {
    let mut infopi = InfoPi::start(&config(&clock_pane("clock")));
    let (base, token) = serve(&infopi).await;
    let mut response = reqwest::Client::new()
        .get(format!("{base}{}", paths::EVENTS))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert!(response.chunk().await.unwrap().is_some());

    infopi.runtime = None;

    let end = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while response.chunk().await.unwrap().is_some() {}
    });
    end.await.expect("the stream ends");
}

#[test]
fn token_file_is_created_once_and_group_readable() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join(TOKEN_FILE);

    let first = DisplayToken::load_or_create(dir.path()).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(text.trim().len(), 64);
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert!(first.matches(text.trim().as_bytes()));
    assert!(!format!("{first:?}").contains(text.trim()));

    let second = DisplayToken::load_or_create(dir.path()).unwrap();
    assert!(second.matches(text.trim().as_bytes()));

    fs::remove_file(&file).unwrap();
    let rotated = DisplayToken::load_or_create(dir.path()).unwrap();
    assert!(!rotated.matches(text.trim().as_bytes()));
}

#[tokio::test]
async fn a_refresh_fetches_right_away_but_not_too_often() {
    let source = MockServer::start().await;
    Mock::given(path("/cal.ics"))
        .respond_with(ResponseTemplate::new(200).set_body_string(feed("one")))
        .mount(&source)
        .await;
    let panes = calendar_pane("cal", &format!("{}/cal.ics", source.uri())) + &clock_pane("clock");
    // the second fetch cannot come sooner than the minimum interval after the first
    let started = Instant::now();
    let infopi = InfoPi::start(&config(&panes));
    let (base, token) = serve(&infopi).await;
    let snapshot = infopi
        .wait_for("the first fetch", |s| {
            s.pages[0].panes[0].status.updated_at_text.is_some()
        })
        .await;
    let status = &snapshot.pages[0].panes[0].status;
    assert!(status.refreshable && !status.refreshing);
    assert!(!snapshot.pages[0].panes[1].status.refreshable);
    let fetches = || async { source.received_requests().await.unwrap().len() };
    assert_eq!(fetches().await, 1);

    let client = reqwest::Client::new();
    let refresh = |id: &str| {
        client
            .post(format!("{base}{}", paths::pane_refresh(id)))
            .bearer_auth(&token)
            .send()
    };
    assert_eq!(refresh("cal").await.unwrap().status(), StatusCode::ACCEPTED);
    let deadline = Instant::now() + common::WAIT;
    while fetches().await < 2 {
        assert!(Instant::now() < deadline, "no second fetch");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(started.elapsed() >= Duration::from_millis(300));

    assert_eq!(
        refresh("clock").await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        refresh("radio").await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    let anonymous = client
        .post(format!("{base}{}", paths::pane_refresh("cal")))
        .send()
        .await
        .unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn serves_calendar_events_of_other_months() {
    let source = MockServer::start().await;
    let feed = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Chor\r\n\
        DTSTART;TZID=Europe/Berlin:20261007T180000\r\nDTEND;TZID=Europe/Berlin:20261007T194500\r\n\
        RRULE:FREQ=WEEKLY\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    Mock::given(path("/cal.ics"))
        .respond_with(ResponseTemplate::new(200).set_body_string(feed))
        .mount(&source)
        .await;
    let panes = format!(
        "\n[[pages.panes]]\nid = \"cal\"\ntype = \"calendar\"\n[[pages.panes.settings.calendars]]\nname = \"Familie\"\nurl = \"{}/cal.ics\"\n",
        source.uri()
    ) + &clock_pane("clock");
    let infopi = InfoPi::start(&config(&panes));
    let (base, token) = serve(&infopi).await;
    let client = reqwest::Client::new();
    let get = |id: &str, from: &str, to: &str| {
        client
            .get(format!("{base}{}", paths::pane_calendar(id, from, to)))
            .bearer_auth(&token)
            .send()
    };
    // no data yet
    assert_eq!(
        get("cal", "2030-05-01", "2030-06-01")
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    infopi
        .wait_for("the calendar", |s| {
            matches!(&s.pages[0].panes[0].layout, Layout::Calendar(_))
        })
        .await;

    let response = get("cal", "2030-05-01", "2030-06-01").await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let Layout::Calendar(calendar) = serde_json::from_str(&response.text().await.unwrap()).unwrap()
    else {
        panic!("not a calendar");
    };
    assert_eq!(
        (calendar.from.as_str(), calendar.to.as_str()),
        ("2030-05-01", "2030-06-01")
    );
    let starts: Vec<_> = calendar.events.iter().map(|e| e.start.as_str()).collect();
    assert_eq!(
        starts,
        [
            "2030-05-01T18:00",
            "2030-05-08T18:00",
            "2030-05-15T18:00",
            "2030-05-22T18:00",
            "2030-05-29T18:00"
        ]
    );

    for (id, from, to, status) in [
        ("clock", "2030-05-01", "2030-06-01", StatusCode::NOT_FOUND),
        ("nope", "2030-05-01", "2030-06-01", StatusCode::NOT_FOUND),
        ("cal", "2030-06-01", "2030-05-01", StatusCode::BAD_REQUEST),
        ("cal", "2030-01-01", "2032-01-01", StatusCode::BAD_REQUEST),
        ("cal", "2030-02-30", "2030-03-01", StatusCode::BAD_REQUEST),
    ] {
        assert_eq!(
            get(id, from, to).await.unwrap().status(),
            status,
            "{id} {from} {to}"
        );
    }
}

#[tokio::test]
async fn serves_departures_from_another_time() {
    let source = MockServer::start().await;
    let later = std::fs::read_to_string(format!(
        "{}/tests/fixtures/departures/later.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    Mock::given(path("/stops/900000001/departures"))
        .and(wiremock::matchers::query_param_is_missing("when"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"departures":[]}"#))
        .mount(&source)
        .await;
    Mock::given(path("/stops/900000001"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"lines":[]}"#))
        .mount(&source)
        .await;
    // asked once, the second request is answered from the cache
    Mock::given(path("/stops/900000001/departures"))
        .and(wiremock::matchers::query_param_contains("when", "T"))
        .respond_with(ResponseTemplate::new(200).set_body_string(later))
        .expect(1)
        .mount(&source)
        .await;
    let panes = "\n[[pages.panes]]\nid = \"stop\"\ntype = \"departures\"\n\
        settings = { stop = { id = \"900000001\", name = \"Musterplatz\" } }\n"
        .to_owned()
        + &clock_pane("clock");
    let infopi = InfoPi::start_redirected(&config(&panes), API, &format!("{}/", source.uri()));
    let (base, token) = serve(&infopi).await;
    infopi
        .wait_for("the departures", |s| {
            matches!(&s.pages[0].panes[0].layout, Layout::Departures(_))
        })
        .await;

    let client = reqwest::Client::new();
    let get = |id: &str, at: String| {
        client
            .get(format!("{base}{}", paths::pane_departures(id, &at)))
            .bearer_auth(&token)
            .send()
    };
    let local = |hours: i64| {
        jiff::ZonedDateTime::now()
            .with_time_zone(jiff::tz::TimeZone::get("Europe/Berlin").unwrap())
            .checked_add(jiff::SignedDuration::from_hours(hours))
            .unwrap()
            .strftime("%Y-%m-%dT%H:%M")
            .to_string()
    };
    for _ in 0..2 {
        let response = get("stop", local(1)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let Layout::Departures(departures) =
            serde_json::from_str(&response.text().await.unwrap()).unwrap()
        else {
            panic!("no departures");
        };
        assert_eq!(departures.from, local(1));
        assert_eq!(departures.stop, "Musterplatz");
    }

    for (id, at, status) in [
        ("clock", local(1), StatusCode::NOT_FOUND),
        ("nope", local(1), StatusCode::NOT_FOUND),
        ("stop", local(-13), StatusCode::BAD_REQUEST),
        ("stop", local(49), StatusCode::BAD_REQUEST),
        ("stop", "17 Uhr".to_owned(), StatusCode::BAD_REQUEST),
    ] {
        assert_eq!(get(id, at).await.unwrap().status(), status, "{id}");
    }
}
