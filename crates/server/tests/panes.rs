// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::collections::HashSet;

use infopi_protocol::{Language, Layout, TextLine};
use infopi_server::config::is_valid_id;
use infopi_server::locale::{LANGUAGES, Locale};
use infopi_server::pane::{FetchError, PANE_TYPES, PaneType, ViewContext, find};
use infopi_server::panes::clock::Clock;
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
fn settings_are_checked_per_field() {
    let webuntis = find("webuntis").unwrap();
    let errors = |text: &str| {
        let mut settings = table(
            r#"school = "s"
username = "u""#,
        );
        settings.extend(table(text));
        webuntis
            .validate_settings(&settings)
            .into_iter()
            .map(|(field, _)| field)
            .collect::<Vec<_>>()
    };
    assert!(errors(r#"server = "https://e.webuntis.com""#).is_empty());
    assert!(errors(r#"server = "http://192.168.1.5:8080/""#).is_empty());
    assert_eq!(errors(""), ["server"]);
    assert_eq!(errors(r#"server = "not a url""#), ["server"]);
    assert_eq!(errors(r#"server = "file:///etc/passwd""#), ["server"]);
    assert_eq!(errors("server = 5"), ["server"]);
    assert_eq!(
        errors(
            r#"server = "https://e.org"
school = " ""#
        ),
        ["school"]
    );
    assert_eq!(
        errors(
            r#"server = "https://e.org"
password = "x""#
        ),
        ["password"]
    );
    assert_eq!(
        errors(
            r#"server = "https://e.org"
colour = "red""#
        ),
        ["colour"]
    );
}

#[test]
fn secrets_are_checked_per_field() {
    let webuntis = find("webuntis").unwrap();
    let errors = |text: &str| {
        webuntis
            .validate_secrets(&table(text))
            .into_iter()
            .map(|(field, _)| field)
            .collect::<Vec<_>>()
    };
    assert!(errors(r#"password = "s3cret""#).is_empty());
    // a missing secret shows on the pane, not as a config error
    assert!(errors("").is_empty());
    assert_eq!(errors(r#"password = """#), ["password"]);
    assert_eq!(errors(r#"server = "https://e.org""#), ["server"]);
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
