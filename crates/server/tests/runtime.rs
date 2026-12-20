// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{InfoPi, clock_pane, config, demo_pane, lines, pane, pane_lines};
use infopi_protocol::{InstanceId, Language};
use infopi_server::config::{Secrets, set_value};
use infopi_server::runtime::until_next_minute;
use jiff::Timestamp;
use toml_edit::{ArrayOfTables, Table, value};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn serve_text(server: &MockServer, at: &str, body: &str) {
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(server)
        .await;
}

async fn serve_status(server: &MockServer, at: &str, status: u16) {
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(ResponseTemplate::new(status))
        .mount(server)
        .await;
}

fn panes(doc: &mut toml_edit::DocumentMut) -> &mut ArrayOfTables {
    doc["pages"][0]["panes"].as_array_of_tables_mut().unwrap()
}

fn demo_table(id: &str, url: &str) -> Table {
    let mut table = Table::new();
    table["id"] = value(id);
    table["type"] = value("demo-http");
    let settings: toml_edit::Value = format!("{{ url = \"{url}\", interval_seconds = 60 }}")
        .parse()
        .unwrap();
    table["settings"] = value(settings);
    table
}

#[tokio::test]
async fn instances_of_one_type_run_independently() {
    let server = MockServer::start().await;
    serve_text(&server, "/a", "a1\n\n  a2  \n").await;
    serve_status(&server, "/b", 500).await;
    let infopi = InfoPi::start(&config(&format!(
        "{}{}{}",
        demo_pane("pane-a", &format!("{}/a", server.uri()), 60),
        demo_pane("pane-b", &format!("{}/b", server.uri()), 60),
        clock_pane("clock"),
    )));

    let snapshot = infopi
        .wait_for("both demo panes fetched", |s| {
            pane_lines(s, "pane-a") == Some(vec!["a1".into(), "a2".into()])
                && pane(s, "pane-b").is_some_and(|p| p.status.error_text.is_some())
        })
        .await;

    let a = pane(&snapshot, "pane-a").unwrap();
    assert_eq!(a.title, "Demo (HTTP)");
    assert_eq!(a.status.error_text, None);
    assert!(!a.status.stale);
    assert!(
        a.status
            .updated_at_text
            .as_deref()
            .unwrap()
            .starts_with("Stand: ")
    );

    let b = pane(&snapshot, "pane-b").unwrap();
    assert_eq!(
        b.status.error_text.as_deref(),
        Some("Datenquelle meldet Fehler 500")
    );
    assert!(lines(b).is_empty());
    // no data to be stale
    assert!(!b.status.stale);
    assert_eq!(b.status.updated_at_text, None);

    let clock = pane(&snapshot, "clock").unwrap();
    assert_eq!(clock.title, "Uhr");
    assert_eq!(clock.status.updated_at_text, None);
    assert_eq!(lines(clock).len(), 2);
}

#[tokio::test]
async fn instances_follow_config_changes_live() {
    let server = MockServer::start().await;
    serve_text(&server, "/a", "alpha").await;
    serve_text(&server, "/b", "bravo").await;
    serve_text(&server, "/c", "charlie").await;
    let mut infopi = InfoPi::start(&config(&demo_pane(
        "pane-a",
        &format!("{}/a", server.uri()),
        60,
    )));
    infopi
        .wait_for("pane-a", |s| {
            pane_lines(s, "pane-a") == Some(vec!["alpha".into()])
        })
        .await;

    let uri = server.uri();
    infopi
        .store
        .update(|doc| panes(doc).push(demo_table("pane-b", &format!("{uri}/b"))))
        .unwrap();
    infopi
        .wait_for("pane-b added", |s| {
            pane_lines(s, "pane-b") == Some(vec!["bravo".into()])
        })
        .await;

    infopi
        .store
        .update(|doc| {
            set_value(
                &mut panes(doc).get_mut(0).unwrap()["settings"]["url"],
                format!("{uri}/c"),
            )
        })
        .unwrap();
    infopi
        .wait_for("pane-a changed", |s| {
            pane_lines(s, "pane-a") == Some(vec!["charlie".into()])
        })
        .await;

    infopi
        .store
        .update(|doc| {
            panes(doc).remove(0);
        })
        .unwrap();
    let snapshot = infopi
        .wait_for("pane-a removed", |s| pane(s, "pane-a").is_none())
        .await;
    assert_eq!(pane_lines(&snapshot, "pane-b"), Some(vec!["bravo".into()]));

    infopi
        .store
        .update(|doc| set_value(&mut panes(doc).get_mut(0).unwrap()["enabled"], false))
        .unwrap();
    infopi
        .wait_for("pane-b disabled", |s| s.pages[0].panes.is_empty())
        .await;

    infopi
        .store
        .update(|doc| set_value(&mut doc["pages"][0]["enabled"], false))
        .unwrap();
    infopi
        .wait_for("page disabled", |s| s.pages.is_empty())
        .await;

    infopi
        .store
        .update(|doc| set_value(&mut doc["general"]["language"], "en"))
        .unwrap();
    infopi
        .wait_for("language switched", |s| s.settings.language == Language::En)
        .await;
}

#[tokio::test]
async fn titles_and_status_follow_the_language() {
    let mut infopi = InfoPi::start(&config(&clock_pane("clock")));
    infopi
        .wait_for("clock", |s| {
            pane(s, "clock").is_some_and(|p| p.title == "Uhr")
        })
        .await;

    infopi
        .store
        .update(|doc| set_value(&mut doc["general"]["language"], "en"))
        .unwrap();
    infopi
        .wait_for("English title", |s| {
            pane(s, "clock").is_some_and(|p| p.title == "Clock")
        })
        .await;
}

#[tokio::test]
async fn marks_data_stale_when_the_source_fails() {
    let server = MockServer::start().await;
    Mock::given(path("/flaky"))
        .respond_with(ResponseTemplate::new(200).set_body_string("fresh"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    serve_status(&server, "/flaky", 503).await;
    let infopi = InfoPi::start(&config(&demo_pane(
        "flaky",
        &format!("{}/flaky", server.uri()),
        1,
    )));

    infopi
        .wait_for("first fetch", |s| {
            pane_lines(s, "flaky") == Some(vec!["fresh".into()])
        })
        .await;
    let snapshot = infopi
        .wait_for("stale after failed refresh", |s| {
            pane(s, "flaky").is_some_and(|p| p.status.stale)
        })
        .await;

    let flaky = pane(&snapshot, "flaky").unwrap();
    assert_eq!(lines(flaky), ["fresh"]);
    assert_eq!(
        flaky.status.error_text.as_deref(),
        Some("Datenquelle meldet Fehler 503")
    );
    assert!(flaky.status.updated_at_text.is_some());
}

#[tokio::test]
async fn shows_cached_data_after_a_restart() {
    let server = MockServer::start().await;
    serve_text(&server, "/news", "cached line").await;
    let mut infopi = InfoPi::start(&config(&demo_pane(
        "news",
        &format!("{}/news", server.uri()),
        60,
    )));
    let before = infopi
        .wait_for("fetch", |s| {
            pane_lines(s, "news") == Some(vec!["cached line".into()])
        })
        .await;
    let updated_at = pane(&before, "news")
        .unwrap()
        .status
        .updated_at_text
        .clone();

    server.reset().await;
    serve_status(&server, "/news", 500).await;
    infopi.restart();

    let snapshot = infopi
        .wait_for("cached data, marked stale", |s| {
            pane(s, "news").is_some_and(|p| p.status.stale)
        })
        .await;
    let news = pane(&snapshot, "news").unwrap();
    assert_eq!(lines(news), ["cached line"]);
    assert_eq!(news.status.updated_at_text, updated_at);
}

#[tokio::test]
async fn cache_is_ignored_when_settings_changed() {
    let server = MockServer::start().await;
    serve_text(&server, "/old", "old").await;
    serve_status(&server, "/new", 500).await;
    let mut infopi = InfoPi::start(&config(&demo_pane(
        "news",
        &format!("{}/old", server.uri()),
        60,
    )));
    infopi
        .wait_for("fetch", |s| {
            pane_lines(s, "news") == Some(vec!["old".into()])
        })
        .await;

    infopi.runtime = None;
    let uri = server.uri();
    infopi
        .store
        .update(|doc| {
            set_value(
                &mut panes(doc).get_mut(0).unwrap()["settings"]["url"],
                format!("{uri}/new"),
            )
        })
        .unwrap();
    infopi.restart();

    let snapshot = infopi
        .wait_for("error without data", |s| {
            pane(s, "news").is_some_and(|p| p.status.error_text.is_some())
        })
        .await;
    assert!(lines(pane(&snapshot, "news").unwrap()).is_empty());
}

#[tokio::test]
async fn secrets_apply_live_and_stay_out_of_the_snapshot() {
    let server = MockServer::start().await;
    Mock::given(path("/private"))
        .and(header("authorization", "Bearer s3cret"))
        .respond_with(ResponseTemplate::new(200).set_body_string("inside"))
        .mount(&server)
        .await;
    serve_status(&server, "/private", 401).await;
    let infopi = InfoPi::start(&config(&demo_pane(
        "private",
        &format!("{}/private", server.uri()),
        60,
    )));
    infopi
        .wait_for("unauthorized", |s| {
            pane(s, "private").and_then(|p| p.status.error_text.as_deref())
                == Some("Datenquelle meldet Fehler 401")
        })
        .await;

    let mut secrets = Secrets::default();
    let mut table = toml::Table::new();
    table.insert("token".into(), "s3cret".into());
    secrets.0.insert(InstanceId("private".into()), table);
    infopi.secrets.send_replace(Arc::new(secrets));

    let snapshot = infopi
        .wait_for("authorized", |s| {
            pane_lines(s, "private") == Some(vec!["inside".into()])
        })
        .await;
    assert!(
        !serde_json::to_string(&*snapshot)
            .unwrap()
            .contains("s3cret")
    );
    let cache = std::fs::read_to_string(infopi.dir.path().join("cache/private.json")).unwrap();
    assert!(!cache.contains("s3cret"));
}

#[test]
fn rerenders_on_the_minute() {
    let at = |text: &str| text.parse::<Timestamp>().unwrap();
    assert_eq!(
        until_next_minute(at("2026-03-02T12:00:00Z")),
        Duration::from_secs(60)
    );
    assert_eq!(
        until_next_minute(at("2026-03-02T12:00:59.5Z")),
        Duration::from_millis(500)
    );
    assert_eq!(
        until_next_minute(at("2026-03-02T12:00:15Z")),
        Duration::from_secs(45)
    );
}
