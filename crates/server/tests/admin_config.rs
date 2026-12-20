// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod admin;

use std::collections::BTreeMap;
use std::fs;
use std::time::Duration;

use admin::{Admin, Browser, expect_error, json};
use infopi_protocol::admin::{
    AdminConfig, ErrorCode, FieldKind, GeneralSettings, MovePage, MovePane, NewPane, PageInput,
    PaneInput, PaneTypeInfo, SearchResult, SecretChange, paths,
};
use infopi_protocol::{DisplayEvent, Language};
use infopi_server::config::{CONFIG_FILE, ConfigStore, SECRETS_FILE};
use infopi_server::panes::departures::API;
use reqwest::StatusCode;
use serde_json::json;
use tokio::sync::broadcast;
use tokio::time::timeout;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const WAIT: Duration = Duration::from_secs(5);
const SECRET: &str = "very-secret-token-7f3a";

const COMMENTED: &str = r#"# kitchen display
version = 1

[general]
language = "de"
time_zone = "Europe/Berlin"
blank_timeout_seconds = 300 # five minutes

# the first page
[[pages]]
id = "home"
title = "Start"

[[pages.panes]]
id = "clock"
type = "clock" # always there

# timetable of the school
[[pages]]
id = "school"
title = "Schule"

[[pages.panes]]
id = "timetable"
type = "webuntis"
settings = { server = "http://127.0.0.1:9", school = "test-school", username = "8m3" } # test
"#;

async fn logged_in(admin: &Admin) -> Browser {
    admin.add_user("anna", false);
    admin.browser().logged_in("anna").await
}

async fn config(browser: &mut Browser) -> AdminConfig {
    let response = browser.get(paths::CONFIG).await;
    assert_eq!(response.status(), StatusCode::OK);
    json(response).await
}

/// the config the answer contains, after checking it succeeded
async fn ok(response: reqwest::Response) -> AdminConfig {
    let status = response.status();
    let text = response.text().await.unwrap();
    assert_eq!(status, StatusCode::OK, "{text}");
    serde_json::from_str(&text).unwrap()
}

fn page(title: &str, enabled: bool) -> PageInput {
    PageInput {
        title: title.to_owned(),
        enabled,
    }
}

fn timetable(server: &str, secrets: &[(&str, SecretChange)]) -> PaneInput {
    PaneInput {
        title: None,
        enabled: true,
        settings: json!({
            "server": server, "school": "test-school", "username": "8m3", "class": "8m3"
        })
        .as_object()
        .unwrap()
        .clone(),
        secrets: secrets
            .iter()
            .map(|(key, change)| ((*key).to_owned(), change.clone()))
            .collect(),
    }
}

fn password(value: &str) -> [(&'static str, SecretChange); 1] {
    [("password", SecretChange::Set(value.to_owned()))]
}

fn ids(config: &AdminConfig) -> Vec<(String, Vec<String>)> {
    config
        .pages
        .iter()
        .map(|page| {
            let panes = page.panes.iter().map(|pane| pane.id.clone()).collect();
            (page.id.clone(), panes)
        })
        .collect()
}

/// the next event of this kind, skipping others
async fn next_event(
    events: &mut broadcast::Receiver<DisplayEvent>,
    wanted: fn(&DisplayEvent) -> bool,
) -> DisplayEvent {
    timeout(WAIT, async {
        loop {
            let event = events.recv().await.unwrap();
            if wanted(&event) {
                return event;
            }
        }
    })
    .await
    .expect("event within time")
}

#[tokio::test]
async fn general_settings_apply_live() {
    let admin = Admin::start().await;
    let mut browser = logged_in(&admin).await;
    let mut events = admin.feed().subscribe();

    let mut general = config(&mut browser).await.general;
    general.blank_timeout_seconds = 42;
    general.time_zone = "America/New_York".to_owned();
    let config = ok(browser.put(paths::GENERAL, &general).await).await;
    assert_eq!(config.general, general);
    let DisplayEvent::SettingsChanged(settings) = next_event(&mut events, |e| {
        matches!(e, DisplayEvent::SettingsChanged(_))
    })
    .await
    else {
        unreachable!()
    };
    assert_eq!(settings.blank_timeout_seconds, 42);

    // all texts change with the language, so the display gets everything anew
    general.language = Language::En;
    ok(browser.put(paths::GENERAL, &general).await).await;
    let DisplayEvent::LayoutChanged(snapshot) =
        next_event(&mut events, |e| matches!(e, DisplayEvent::LayoutChanged(_))).await
    else {
        unreachable!()
    };
    assert_eq!(snapshot.settings.language, Language::En);

    let file = fs::read_to_string(admin.dir.path().join(CONFIG_FILE)).unwrap();
    assert!(file.contains("blank_timeout_seconds = 42"), "{file}");
}

#[tokio::test]
async fn invalid_settings_are_refused_with_translated_field_errors() {
    let admin = Admin::start().await;
    let mut browser = logged_in(&admin).await;
    let before = fs::read_to_string(admin.dir.path().join(CONFIG_FILE)).unwrap();
    let general = GeneralSettings {
        language: Language::De,
        time_zone: "Mars/Olympus".to_owned(),
        blank_timeout_seconds: 5,
    };

    let error = expect_error(
        browser.put(paths::GENERAL, &general).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorCode::Invalid,
    )
    .await;
    let fields: BTreeMap<_, _> = error
        .fields
        .iter()
        .map(|f| (f.field.as_str(), f.message.as_str()))
        .collect();
    assert_eq!(
        fields,
        BTreeMap::from([
            ("blank_timeout_seconds", "Ganze Zahl von 10 bis 86400"),
            (
                "time_zone",
                "Unbekannte Zeitzone, erwartet wird ein Name wie Europe/Berlin"
            ),
        ])
    );

    browser.language = Some("en-GB,en;q=0.9,de;q=0.5");
    let error = expect_error(
        browser.put(paths::GENERAL, &general).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorCode::Invalid,
    )
    .await;
    let timeout = error
        .fields
        .iter()
        .find(|f| f.field == "blank_timeout_seconds")
        .unwrap();
    assert_eq!(timeout.message, "Whole number from 10 to 86400");

    let after = fs::read_to_string(admin.dir.path().join(CONFIG_FILE)).unwrap();
    assert_eq!(after, before);
}

#[tokio::test]
async fn pages_can_be_added_changed_moved_and_removed() {
    let admin = Admin::with_config(COMMENTED).await;
    let mut browser = logged_in(&admin).await;
    let mut events = admin.feed().subscribe();

    let config = ok(browser.post(paths::PAGES, page(" Wetter ", true)).await).await;
    let weather = config.pages[2].clone();
    assert_eq!(weather.title, "Wetter");
    assert!(weather.enabled);
    assert_eq!(weather.id.len(), 12);
    next_event(&mut events, |e| matches!(e, DisplayEvent::LayoutChanged(_))).await;

    let config = ok(browser
        .put(&paths::page(&weather.id), page("Weather", false))
        .await)
    .await;
    assert_eq!(config.pages[2].title, "Weather");
    assert!(!config.pages[2].enabled);

    let config = ok(browser
        .post(&paths::page_move(&weather.id), MovePage { index: 0 })
        .await)
    .await;
    let order: Vec<_> = config.pages.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(order, [weather.id.as_str(), "home", "school"]);
    let config = ok(browser
        .post(&paths::page_move("home"), MovePage { index: 99 })
        .await)
    .await;
    let order: Vec<_> = config.pages.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(order, [weather.id.as_str(), "school", "home"]);

    expect_error(
        browser.delete(&paths::page("school")).await,
        StatusCode::CONFLICT,
        ErrorCode::PageNotEmpty,
    )
    .await;
    let config = ok(browser.delete(&paths::page(&weather.id)).await).await;
    assert_eq!(config.pages.len(), 2);

    expect_error(
        browser.put(&paths::page("nothing"), page("x", true)).await,
        StatusCode::NOT_FOUND,
        ErrorCode::NoSuchPage,
    )
    .await;
    let error = expect_error(
        browser.put(&paths::page("home"), page("  ", true)).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorCode::Invalid,
    )
    .await;
    assert_eq!(error.fields[0].field, "title");
}

#[tokio::test]
async fn panes_can_be_added_changed_moved_and_removed() {
    let admin = Admin::with_config(COMMENTED).await;
    let mut browser = logged_in(&admin).await;

    let new = NewPane {
        pane_type: "webuntis".to_owned(),
        pane: timetable("https://b.webuntis.com", &password("pw")),
    };
    let config = ok(browser.post(&paths::page_panes("home"), new).await).await;
    let added = config.pages[0].panes[1].clone();
    assert_eq!(added.pane_type, "webuntis");
    assert_eq!(added.settings["server"], "https://b.webuntis.com");
    assert_eq!(added.settings["class"], "8m3");

    let mut change = timetable("https://c.webuntis.com", &[]);
    change.title = Some("Stunden".to_owned());
    change.enabled = false;
    change.settings.remove("class");
    let config = ok(browser.put(&paths::pane(&added.id), change).await).await;
    let changed = &config.pages[0].panes[1];
    assert_eq!(changed.title.as_deref(), Some("Stunden"));
    assert!(!changed.enabled);
    assert_eq!(changed.settings.len(), 3);

    let config = ok(browser
        .post(
            &paths::pane_move(&added.id),
            MovePane {
                page: "school".to_owned(),
                index: 0,
            },
        )
        .await)
    .await;
    assert_eq!(
        ids(&config),
        [
            ("home".to_owned(), vec!["clock".to_owned()]),
            (
                "school".to_owned(),
                vec![added.id.clone(), "timetable".to_owned()]
            ),
        ]
    );
    let config = ok(browser
        .post(
            &paths::pane_move(&added.id),
            MovePane {
                page: "school".to_owned(),
                index: 1,
            },
        )
        .await)
    .await;
    assert_eq!(config.pages[1].panes[1].id, added.id);

    let config = ok(browser.delete(&paths::pane("clock")).await).await;
    assert!(config.pages[0].panes.is_empty());
    expect_error(
        browser.delete(&paths::pane("clock")).await,
        StatusCode::NOT_FOUND,
        ErrorCode::NoSuchPane,
    )
    .await;

    // the file still parses to the same structure after a restart
    drop(admin.runtime);
    let store = ConfigStore::open(admin.dir.path()).unwrap();
    let pages: Vec<(String, Vec<String>)> = store
        .current()
        .pages
        .iter()
        .map(|p| {
            let panes = p.panes.iter().map(|pane| pane.id.0.clone()).collect();
            (p.id.0.clone(), panes)
        })
        .collect();
    assert_eq!(pages, ids(&config));
}

#[tokio::test]
async fn invalid_pane_settings_name_the_field() {
    let admin = Admin::with_config(COMMENTED).await;
    let mut browser = logged_in(&admin).await;

    let mut input = timetable("ftp://example.org", &password("pw"));
    input.settings.insert("school".to_owned(), json!(" "));
    input.settings.insert("colour".to_owned(), json!("red"));
    let error = expect_error(
        browser.put(&paths::pane("timetable"), input).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorCode::Invalid,
    )
    .await;
    let mut fields: Vec<_> = error.fields.iter().map(|f| f.field.as_str()).collect();
    fields.sort();
    assert_eq!(
        fields,
        ["settings.colour", "settings.school", "settings.server"]
    );

    let error = expect_error(
        browser
            .put(
                &paths::pane("timetable"),
                timetable("https://e.org", &password(" ")),
            )
            .await,
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorCode::Invalid,
    )
    .await;
    assert_eq!(error.fields[0].field, "secrets.password");

    let unknown = NewPane {
        pane_type: "teleporter".to_owned(),
        pane: timetable("https://e.org", &[]),
    };
    let error = expect_error(
        browser.post(&paths::page_panes("home"), unknown).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorCode::Invalid,
    )
    .await;
    assert_eq!(error.fields[0].field, "type");
}

#[tokio::test]
async fn edits_keep_the_comments_and_the_structure_of_the_file() {
    let admin = Admin::with_config(COMMENTED).await;
    let mut browser = logged_in(&admin).await;
    let path = admin.dir.path().join(CONFIG_FILE);

    let mut general = config(&mut browser).await.general;
    general.blank_timeout_seconds = 600;
    ok(browser.put(paths::GENERAL, &general).await).await;
    ok(browser
        .put(
            &paths::pane("timetable"),
            timetable("http://127.0.0.1:8", &password("pw")),
        )
        .await)
    .await;
    ok(browser
        .post(&paths::page_move("school"), MovePage { index: 0 })
        .await)
    .await;
    let file = fs::read_to_string(&path).unwrap();
    for comment in [
        "# kitchen display",
        "blank_timeout_seconds = 600 # five minutes",
        "# the first page",
        r#"type = "clock" # always there"#,
        "# timetable of the school",
        "# test",
    ] {
        assert!(file.contains(comment), "{comment:?} missing in:\n{file}");
    }
    // the moved page comes first, with its comment and pane
    let school = file.find("# timetable of the school").unwrap();
    let timetable = file.find(r#"id = "timetable""#).unwrap();
    let home = file.find(r#"id = "home""#).unwrap();
    assert!(school < timetable && timetable < home, "{file}");
}

#[tokio::test]
async fn secret_values_never_leave_the_server() {
    let admin = Admin::with_config(COMMENTED).await;
    let mut browser = logged_in(&admin).await;
    let mut events = admin.feed().subscribe();
    let mut bodies = Vec::new();

    let new = NewPane {
        pane_type: "webuntis".to_owned(),
        pane: timetable(
            "https://a.webuntis.com",
            &[("password", SecretChange::Set(SECRET.to_owned()))],
        ),
    };
    let response = browser.post(&paths::page_panes("home"), new).await;
    bodies.push(response.text().await.unwrap());
    let response = browser
        .put(
            &paths::pane("timetable"),
            timetable(
                "http://127.0.0.1:9",
                &[("password", SecretChange::Set(SECRET.to_owned()))],
            ),
        )
        .await;
    bodies.push(response.text().await.unwrap());
    for path in [
        paths::CONFIG,
        paths::PANE_TYPES,
        paths::TIME_ZONES,
        paths::SESSION,
        paths::USERS,
        paths::INFO,
    ] {
        bodies.push(browser.get(path).await.text().await.unwrap());
    }
    // invalid input echoes nothing back either
    let mut invalid = timetable(
        "not a url",
        &[("password", SecretChange::Set(SECRET.to_owned()))],
    );
    invalid.title = Some(" ".to_owned());
    bodies.push(
        browser
            .put(&paths::pane("timetable"), invalid)
            .await
            .text()
            .await
            .unwrap(),
    );

    let config: AdminConfig = serde_json::from_str(&bodies[2]).unwrap();
    let timetable = &config.pages[1].panes[0];
    assert_eq!(timetable.secrets_set, ["password"]);
    for body in &bodies {
        assert!(!body.contains(SECRET), "{body}");
    }

    // and nothing reaches the display: the layout events, the snapshot
    let mut display = vec![serde_json::to_string(&*admin.feed().snapshot()).unwrap()];
    while let Ok(Ok(event)) = timeout(Duration::from_millis(500), events.recv()).await {
        display.push(event.data());
    }
    assert!(display.len() > 2, "{display:?}");
    for message in &display {
        assert!(!message.contains(SECRET), "{message}");
    }

    assert!(
        fs::read_to_string(admin.dir.path().join(SECRETS_FILE))
            .unwrap()
            .contains(SECRET)
    );
    assert!(
        !fs::read_to_string(admin.dir.path().join(CONFIG_FILE))
            .unwrap()
            .contains(SECRET)
    );
}

#[tokio::test]
async fn secrets_are_kept_replaced_and_removed_with_the_pane() {
    let admin = Admin::with_config(COMMENTED).await;
    let mut browser = logged_in(&admin).await;
    let secrets_file = admin.dir.path().join(SECRETS_FILE);
    let stored = || fs::read_to_string(&secrets_file).unwrap();

    let config = ok(browser
        .put(
            &paths::pane("timetable"),
            timetable("https://e.org/", &password("one")),
        )
        .await)
    .await;
    assert_eq!(config.pages[1].panes[0].secrets_set, ["password"]);

    // not mentioned: kept
    ok(browser
        .put(&paths::pane("timetable"), timetable("https://e.org/x", &[]))
        .await)
    .await;
    assert!(stored().contains("one"));

    let error = expect_error(
        browser
            .put(
                &paths::pane("timetable"),
                timetable("https://e.org/", &[("password", SecretChange::Clear)]),
            )
            .await,
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorCode::Invalid,
    )
    .await;
    assert_eq!(error.fields[0].field, "secrets.password");
    assert!(stored().contains("one"));

    ok(browser
        .put(
            &paths::pane("timetable"),
            timetable("https://e.org/", &password("two")),
        )
        .await)
    .await;
    assert!(stored().contains("two") && !stored().contains("one"));

    ok(browser.delete(&paths::pane("timetable")).await).await;
    assert!(!stored().contains("two"));
}

#[tokio::test]
async fn pane_types_describe_their_fields_in_the_request_language() {
    let admin = Admin::start().await;
    let mut browser = logged_in(&admin).await;

    let types: Vec<PaneTypeInfo> = json(browser.get(paths::PANE_TYPES).await).await;
    let webuntis = types.iter().find(|t| t.id == "webuntis").unwrap();
    assert_eq!(webuntis.name, "Stundenplan (WebUntis)");
    let fields: Vec<_> = webuntis
        .fields
        .iter()
        .map(|f| (f.key.as_str(), f.label.as_str(), &f.kind, f.required))
        .collect();
    assert_eq!(
        fields,
        [
            (
                "server",
                "Server, etwa https://schule.webuntis.com",
                &FieldKind::Url,
                true
            ),
            (
                "school",
                "Schulname (wie in der WebUntis-Adresse nach school=)",
                &FieldKind::Text,
                true
            ),
            ("username", "Benutzername", &FieldKind::Text, true),
            ("password", "Passwort", &FieldKind::Secret, true),
            (
                "class",
                "Klasse (leer: die Klasse des Benutzers)",
                &FieldKind::Text,
                false
            ),
        ]
    );

    browser.language = Some("en");
    let types: Vec<PaneTypeInfo> = json(browser.get(paths::PANE_TYPES).await).await;
    let clock = types.iter().find(|t| t.id == "clock").unwrap();
    assert_eq!(clock.name, "Clock");

    let zones: Vec<String> = json(browser.get(paths::TIME_ZONES).await).await;
    assert!(zones.iter().any(|z| z == "Europe/Berlin"));
    assert!(zones.is_sorted());
}

#[tokio::test]
async fn config_changes_need_a_session_and_a_changed_password() {
    let admin = Admin::start().await;
    admin.add_user("anna", true);
    let mut anonymous = admin.browser();
    let mut forced = admin.browser().logged_in("anna").await;
    for browser in [&mut anonymous, &mut forced] {
        let status = browser.get(paths::CONFIG).await.status();
        assert!(
            [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&status),
            "{status}"
        );
        let status = browser.post(paths::PAGES, page("x", true)).await.status();
        assert!(
            [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&status),
            "{status}"
        );
    }
}

#[tokio::test]
async fn search_fields_ask_the_pane_types_source() {
    let source = MockServer::start().await;
    let locations = std::fs::read_to_string(format!(
        "{}/tests/fixtures/departures/locations.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    Mock::given(path("/locations"))
        .and(query_param("query", "Muster platz"))
        .respond_with(ResponseTemplate::new(200).set_body_string(locations))
        .mount(&source)
        .await;
    Mock::given(path("/locations"))
        .and(query_param("query", "kaputt"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&source)
        .await;
    let admin = Admin::start_redirected(API, &format!("{}/", source.uri())).await;
    let mut browser = logged_in(&admin).await;

    let found: Vec<SearchResult> = json(
        browser
            .get(&paths::field_search("departures", "stop", "Muster platz"))
            .await,
    )
    .await;
    let names: Vec<_> = found.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "S+U Musterplatz (Berlin)",
            "Musterplatz/Ecke Beispielstr. (Berlin)"
        ]
    );
    assert_eq!(found[0].id, "900000001");

    expect_error(
        browser
            .get(&paths::field_search("departures", "stop", "kaputt"))
            .await,
        StatusCode::BAD_GATEWAY,
        ErrorCode::SearchFailed,
    )
    .await;
    for (pane_type, field) in [
        ("departures", "lines"),
        ("calendar", "calendars"),
        ("nope", "stop"),
    ] {
        expect_error(
            browser
                .get(&paths::field_search(pane_type, field, "x"))
                .await,
            StatusCode::NOT_FOUND,
            ErrorCode::NotFound,
        )
        .await;
    }
    let long = "x".repeat(101);
    assert_eq!(
        browser
            .get(&paths::field_search("departures", "stop", &long))
            .await
            .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
}
