mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use common::{EventReader, Kiosk, clock_pane, config, demo_pane, lines};
use infokiosk_protocol::{DisplayEvent, Snapshot, paths};
use infokiosk_server::config::set_value;
use infokiosk_server::display_api;
use infokiosk_server::token::{DisplayToken, TOKEN_FILE};
use reqwest::StatusCode;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

/// serves the display API on a free port, returns its base URL and the token
async fn serve(kiosk: &Kiosk) -> (String, String) {
    let token = DisplayToken::load_or_create(kiosk.dir.path()).unwrap();
    let text = fs::read_to_string(kiosk.dir.path().join(TOKEN_FILE))
        .unwrap()
        .trim()
        .to_owned();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = display_api::router(kiosk.feed(), Arc::new(token));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, text)
}

#[tokio::test]
async fn rejects_requests_without_the_right_token() {
    let kiosk = Kiosk::start(&config(&clock_pane("clock")));
    let (base, token) = serve(&kiosk).await;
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
    let kiosk = Kiosk::start(&config(&clock_pane("clock")));
    let (base, token) = serve(&kiosk).await;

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
        .respond_with(ResponseTemplate::new(200).set_body_string("arrived"))
        .mount(&server)
        .await;
    let mut kiosk = Kiosk::start(&config(&format!(
        "{}{}",
        clock_pane("clock"),
        demo_pane("later", &format!("{}/later", server.uri()), 1)
    )));
    let (base, token) = serve(&kiosk).await;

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
        .next_matching(|e| matches!(e, DisplayEvent::PaneUpdated(p) if lines(p) == ["arrived"]))
        .await;
    let DisplayEvent::PaneUpdated(pane) = event else {
        unreachable!()
    };
    assert_eq!(pane.instance_id.0, "later");
    assert_eq!(pane.status.error_text, None);

    kiosk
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

    kiosk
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
    let mut kiosk = Kiosk::start(&config(&clock_pane("clock")));
    let (base, token) = serve(&kiosk).await;
    let mut response = reqwest::Client::new()
        .get(format!("{base}{}", paths::EVENTS))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert!(response.chunk().await.unwrap().is_some());

    kiosk.runtime = None;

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
