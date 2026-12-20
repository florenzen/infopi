// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{InfoPi, calendar_pane, clock_pane, config, feed, lines, pane, pane_titles, titles};
use infopi_protocol::{InstanceId, Language};
use infopi_server::config::{Secrets, set_value};
use infopi_server::runtime::until_next_minute;
use jiff::Timestamp;
use toml_edit::{ArrayOfTables, DocumentMut, Table, value};
use wiremock::matchers::{body_partial_json, method, path};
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

fn calendar_table(id: &str, url: &str) -> Table {
    let mut table = Table::new();
    table["id"] = value(id);
    table["type"] = value("calendar");
    let settings: toml_edit::Value =
        format!("{{ calendars = [{{ name = \"Test\", url = \"{url}\" }}] }}")
            .parse()
            .unwrap();
    table["settings"] = value(settings);
    table
}

fn calendar_url(doc: &mut DocumentMut, index: usize) -> &mut toml_edit::Item {
    &mut panes(doc).get_mut(index).unwrap()["settings"]["calendars"][0]["url"]
}

#[tokio::test]
async fn instances_of_one_type_run_independently() {
    let server = MockServer::start().await;
    serve_text(&server, "/a", &feed("a1")).await;
    serve_status(&server, "/b", 500).await;
    let infopi = InfoPi::start(&config(&format!(
        "{}{}{}",
        calendar_pane("pane-a", &format!("{}/a", server.uri())),
        calendar_pane("pane-b", &format!("{}/b", server.uri())),
        clock_pane("clock"),
    )));

    let snapshot = infopi
        .wait_for("both calendars fetched", |s| {
            pane_titles(s, "pane-a") == Some(vec!["a1".into()])
                && pane(s, "pane-b").is_some_and(|p| p.status.error_text.is_some())
        })
        .await;

    let a = pane(&snapshot, "pane-a").unwrap();
    assert_eq!(a.title, "Kalender");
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
    serve_text(&server, "/a", &feed("alpha")).await;
    serve_text(&server, "/b", &feed("bravo")).await;
    serve_text(&server, "/c", &feed("charlie")).await;
    let mut infopi = InfoPi::start(&config(&calendar_pane(
        "pane-a",
        &format!("{}/a", server.uri()),
    )));
    infopi
        .wait_for("pane-a", |s| {
            pane_titles(s, "pane-a") == Some(vec!["alpha".into()])
        })
        .await;

    let uri = server.uri();
    infopi
        .store
        .update(|doc| panes(doc).push(calendar_table("pane-b", &format!("{uri}/b"))))
        .unwrap();
    infopi
        .wait_for("pane-b added", |s| {
            pane_titles(s, "pane-b") == Some(vec!["bravo".into()])
        })
        .await;

    infopi
        .store
        .update(|doc| set_value(calendar_url(doc, 0), format!("{uri}/c")))
        .unwrap();
    infopi
        .wait_for("pane-a changed", |s| {
            pane_titles(s, "pane-a") == Some(vec!["charlie".into()])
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
    assert_eq!(pane_titles(&snapshot, "pane-b"), Some(vec!["bravo".into()]));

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
        .respond_with(ResponseTemplate::new(200).set_body_string(feed("fresh")))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    serve_status(&server, "/flaky", 503).await;
    let infopi = InfoPi::start(&config(&calendar_pane(
        "flaky",
        &format!("{}/flaky", server.uri()),
    )));

    infopi
        .wait_for("first fetch", |s| {
            pane_titles(s, "flaky") == Some(vec!["fresh".into()])
        })
        .await;
    assert!(infopi.feed().refresh(&InstanceId("flaky".into())));
    let snapshot = infopi
        .wait_for("stale after failed refresh", |s| {
            pane(s, "flaky").is_some_and(|p| p.status.stale)
        })
        .await;

    let flaky = pane(&snapshot, "flaky").unwrap();
    assert_eq!(titles(flaky), ["fresh"]);
    assert_eq!(
        flaky.status.error_text.as_deref(),
        Some("Datenquelle meldet Fehler 503")
    );
    assert!(flaky.status.updated_at_text.is_some());
}

#[tokio::test]
async fn shows_cached_data_after_a_restart() {
    let server = MockServer::start().await;
    serve_text(&server, "/cal", &feed("cached")).await;
    let mut infopi = InfoPi::start(&config(&calendar_pane(
        "cal",
        &format!("{}/cal", server.uri()),
    )));
    let before = infopi
        .wait_for("fetch", |s| {
            pane_titles(s, "cal") == Some(vec!["cached".into()])
        })
        .await;
    let updated_at = pane(&before, "cal").unwrap().status.updated_at_text.clone();

    server.reset().await;
    serve_status(&server, "/cal", 500).await;
    infopi.restart();

    let snapshot = infopi
        .wait_for("cached data, marked stale", |s| {
            pane(s, "cal").is_some_and(|p| p.status.stale)
        })
        .await;
    let cal = pane(&snapshot, "cal").unwrap();
    assert_eq!(titles(cal), ["cached"]);
    assert_eq!(cal.status.updated_at_text, updated_at);
}

#[tokio::test]
async fn cache_is_ignored_when_settings_changed() {
    let server = MockServer::start().await;
    serve_text(&server, "/old", &feed("old")).await;
    serve_status(&server, "/new", 500).await;
    let mut infopi = InfoPi::start(&config(&calendar_pane(
        "cal",
        &format!("{}/old", server.uri()),
    )));
    infopi
        .wait_for("fetch", |s| {
            pane_titles(s, "cal") == Some(vec!["old".into()])
        })
        .await;

    infopi.runtime = None;
    let uri = server.uri();
    infopi
        .store
        .update(|doc| set_value(calendar_url(doc, 0), format!("{uri}/new")))
        .unwrap();
    infopi.restart();

    let snapshot = infopi
        .wait_for("error without data", |s| {
            pane(s, "cal").is_some_and(|p| p.status.error_text.is_some())
        })
        .await;
    assert!(lines(pane(&snapshot, "cal").unwrap()).is_empty());
}

#[tokio::test]
async fn secrets_apply_live_and_stay_out_of_the_snapshot() {
    let server = MockServer::start().await;
    // the password arrived: an answer that tells this apart from other failures
    Mock::given(method("POST"))
        .and(path("/WebUntis/jsonrpc.do"))
        .and(body_partial_json(
            serde_json::json!({"params": {"password": "s3cret"}}),
        ))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let infopi = InfoPi::start(&config(&format!(
        "\n[[pages.panes]]\nid = \"private\"\ntype = \"webuntis\"\n\
        settings = {{ server = \"{}\", school = \"test-school\", username = \"8m3\" }}\n",
        server.uri()
    )));
    infopi
        .wait_for("no password", |s| {
            pane(s, "private").and_then(|p| p.status.error_text.as_deref())
                == Some("Zugangsdaten fehlen")
        })
        .await;

    let mut secrets = Secrets::default();
    let mut table = toml::Table::new();
    table.insert("password".into(), "s3cret".into());
    secrets.0.insert(InstanceId("private".into()), table);
    infopi.secrets.send_replace(Arc::new(secrets));

    let snapshot = infopi
        .wait_for("password sent", |s| {
            pane(s, "private").and_then(|p| p.status.error_text.as_deref())
                == Some("Datenquelle meldet Fehler 503")
        })
        .await;
    assert!(
        !serde_json::to_string(&*snapshot)
            .unwrap()
            .contains("s3cret")
    );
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
