// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::collections::HashSet;

use infokiosk_protocol::{Detail, Language, Layout, TextLine};
use infokiosk_server::config::is_valid_id;
use infokiosk_server::locale::{LANGUAGES, Locale};
use infokiosk_server::pane::{FetchError, PANE_TYPES, PaneType, ViewContext, find};
use infokiosk_server::panes::clock::Clock;
use infokiosk_server::panes::demo_http::{Data, DemoHttp, Settings};
use jiff::tz::TimeZone;

fn ctx(language: Language) -> ViewContext {
    ViewContext {
        locale: Locale::new(language, TimeZone::get("Europe/Berlin").unwrap()),
        now: "2026-03-02T13:05:00Z".parse().unwrap(),
    }
}

fn table(text: &str) -> toml::Table {
    text.parse().unwrap()
}

#[test]
fn registry_ids_are_unique_and_names_translated() {
    let mut ids = HashSet::new();
    for pane_type in PANE_TYPES {
        assert!(is_valid_id(pane_type.id()), "{}", pane_type.id());
        assert!(ids.insert(pane_type.id()), "duplicate {}", pane_type.id());
        for language in LANGUAGES {
            let locale = Locale::new(language, TimeZone::UTC);
            // a missing key panics in debug builds
            locale.text(pane_type.name(), None);
            for field in pane_type.fields() {
                locale.text(field.label, None);
            }
        }
    }
    assert!(find("clock").is_some());
    assert!(find("radio").is_none());
}

#[test]
fn clock_shows_local_time_and_date() {
    let layout = Clock::view(&Default::default(), &(), &ctx(Language::De));
    let line = |text: &str| TextLine {
        text: text.into(),
        detail: None,
    };
    assert_eq!(
        layout,
        Layout::Text {
            lines: vec![line("14:05"), line("Mo., 2. März")]
        }
    );

    let Layout::Text { lines } = Clock::view(&Default::default(), &(), &ctx(Language::En)) else {
        panic!("not text");
    };
    assert_eq!(lines[1].text, "Mon, 2 March");
}

#[test]
fn demo_http_lines_have_details() {
    let settings = Settings {
        url: "https://example.org".into(),
        interval_seconds: 60,
    };
    let data = Data {
        lines: vec!["one".into(), "two".into()],
    };

    let Layout::Text { lines } = DemoHttp::view(&settings, &data, &ctx(Language::De)) else {
        panic!("not text");
    };

    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines[1].detail,
        Some(Detail {
            title: "two".into(),
            lines: vec!["Zeile 2 von 2".into()]
        })
    );
}

#[test]
fn settings_are_checked_per_field() {
    let demo = find("demo-http").unwrap();
    let errors = |text: &str| {
        demo.validate_settings(&table(text))
            .into_iter()
            .map(|(field, _)| field)
            .collect::<Vec<_>>()
    };
    assert!(errors(r#"url = "https://example.org/a.txt""#).is_empty());
    assert!(errors(r#"url = "http://192.168.1.5:8080/""#).is_empty());
    assert_eq!(errors(""), ["url"]);
    assert_eq!(errors(r#"url = "not a url""#), ["url"]);
    assert_eq!(errors(r#"url = "file:///etc/passwd""#), ["url"]);
    assert_eq!(errors("url = 5"), ["url"]);
    assert_eq!(
        errors(
            r#"url = "https://e.org"
interval_seconds = 86401"#
        ),
        ["interval_seconds"]
    );
    assert_eq!(
        errors(
            r#"url = "https://e.org"
interval_seconds = "60""#
        ),
        ["interval_seconds"]
    );
    assert_eq!(
        errors(
            r#"url = "https://e.org"
token = "x""#
        ),
        ["token"]
    );
    assert_eq!(
        errors(
            r#"url = "https://e.org"
colour = "red""#
        ),
        ["colour"]
    );
}

#[test]
fn secrets_are_checked_per_field() {
    let demo = find("demo-http").unwrap();
    let errors = |text: &str| {
        demo.validate_secrets(&table(text))
            .into_iter()
            .map(|(field, _)| field)
            .collect::<Vec<_>>()
    };
    assert!(errors(r#"token = "s3cret""#).is_empty());
    assert!(errors("").is_empty());
    assert_eq!(errors(r#"token = """#), ["token"]);
    assert_eq!(errors(r#"url = "https://e.org""#), ["url"]);
}

#[test]
fn fetch_errors_are_translated() {
    let de = ctx(Language::De).locale;
    let en = ctx(Language::En).locale;
    assert_eq!(
        FetchError::Status(404).text(&de),
        "Datenquelle meldet Fehler 404"
    );
    assert_eq!(
        FetchError::Status(404).text(&en),
        "Data source reported error 404"
    );
    assert_eq!(
        FetchError::Network("refused".into()).text(&de),
        "Datenquelle nicht erreichbar"
    );
    assert_eq!(
        FetchError::MissingSecret("token").text(&en),
        "Credentials missing"
    );
}
