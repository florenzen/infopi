// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use fluent_syntax::ast::{Entry, Expression, InlineExpression, Pattern, PatternElement};
use infokiosk_protocol::Language;
use infokiosk_server::locale::{LANGUAGES, Locale, ftl_source};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

fn de() -> Locale {
    Locale::new(Language::De, TimeZone::get("Europe/Berlin").unwrap())
}

fn en() -> Locale {
    Locale::new(Language::En, TimeZone::get("Europe/Berlin").unwrap())
}

fn ts(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn plus(at: Timestamp, seconds: i64) -> Timestamp {
    at.checked_add(SignedDuration::from_secs(seconds)).unwrap()
}

/// message ID → variables it uses
fn messages(language: Language) -> BTreeMap<String, BTreeSet<String>> {
    let resource = fluent_syntax::parser::parse(ftl_source(language))
        .unwrap_or_else(|(_, errors)| panic!("{language:?}: {errors:?}"));
    resource
        .body
        .iter()
        .filter_map(|entry| match entry {
            Entry::Message(message) => {
                let mut variables = BTreeSet::new();
                if let Some(pattern) = &message.value {
                    pattern_variables(pattern, &mut variables);
                }
                Some((message.id.name.to_owned(), variables))
            }
            _ => None,
        })
        .collect()
}

fn pattern_variables(pattern: &Pattern<&str>, out: &mut BTreeSet<String>) {
    for element in &pattern.elements {
        if let PatternElement::Placeable { expression } = element {
            expression_variables(expression, out);
        }
    }
}

fn expression_variables(expression: &Expression<&str>, out: &mut BTreeSet<String>) {
    match expression {
        Expression::Inline(inline) => inline_variables(inline, out),
        Expression::Select { selector, variants } => {
            inline_variables(selector, out);
            for variant in variants {
                pattern_variables(&variant.value, out);
            }
        }
    }
}

fn inline_variables(inline: &InlineExpression<&str>, out: &mut BTreeSet<String>) {
    match inline {
        InlineExpression::VariableReference { id } => {
            out.insert(id.name.to_owned());
        }
        InlineExpression::Placeable { expression } => expression_variables(expression, out),
        _ => {}
    }
}

#[test]
fn every_message_exists_in_every_language_with_the_same_variables() {
    let reference = messages(Language::De);
    assert!(!reference.is_empty());
    for language in LANGUAGES {
        assert_eq!(messages(language), reference, "{language:?}");
    }
}

/// Keys of `Message::new("…")` and the `label`/`NAME` constants in the source; only
/// formatting would notice a missing one, in a debug assertion.
fn used_keys() -> BTreeSet<String> {
    fn scan(dir: &std::path::Path, keys: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                scan(&path, keys);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let source = std::fs::read_to_string(&path).unwrap();
                for marker in ["Message::new(\"", "label: \"", "NAME: &'static str = \""] {
                    for (start, _) in source.match_indices(marker) {
                        let rest = &source[start + marker.len()..];
                        keys.insert(rest[..rest.find('"').unwrap()].to_owned());
                    }
                }
            }
        }
    }
    let mut keys = BTreeSet::new();
    scan(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")),
        &mut keys,
    );
    keys
}

#[test]
fn every_key_in_the_source_exists() {
    let keys = used_keys();
    assert!(
        keys.contains("config-required"),
        "the scan finds keys: {keys:?}"
    );
    assert!(
        keys.contains("demo-http-url"),
        "the scan finds labels: {keys:?}"
    );
    let messages = messages(Language::De);
    for key in keys {
        assert!(messages.contains_key(&key), "missing message {key:?}");
    }
}

#[test]
fn formats_time_of_day_in_the_time_zone() {
    let at = ts("2026-07-01T12:05:00Z");
    assert_eq!(de().time(at), "14:05");
    assert_eq!(en().time(at), "14:05");
    assert_eq!(de().time(ts("2026-01-15T07:03:00Z")), "08:03");
}

#[test]
fn formats_dates_in_both_languages() {
    let at = ts("2026-03-02T12:00:00Z");
    assert_eq!(de().date(at), "Mo., 2. März");
    assert_eq!(en().date(at), "Mon, 2 March");
}

#[test]
fn date_follows_the_local_day_not_utc() {
    // still Wednesday 1 July in UTC
    let at = ts("2026-07-01T23:30:00Z");
    assert_eq!(de().date(at), "Do., 2. Juli");
    assert_eq!(en().date(at), "Thu, 2 July");
}

#[test]
fn time_across_daylight_saving_changes() {
    // spring forward at 01:00 UTC: 02:00 CET becomes 03:00 CEST
    assert_eq!(de().time(ts("2026-03-29T00:59:00Z")), "01:59");
    assert_eq!(de().time(ts("2026-03-29T01:00:00Z")), "03:00");
    // fall back at 01:00 UTC: 03:00 CEST becomes 02:00 CET, so 02:30 happens twice
    assert_eq!(de().time(ts("2026-10-25T00:30:00Z")), "02:30");
    assert_eq!(de().time(ts("2026-10-25T01:30:00Z")), "02:30");
}

#[test]
fn day_labels_count_calendar_days_across_daylight_saving_changes() {
    // Saturday 23:30 CET
    let now = ts("2026-03-28T22:30:00Z");
    assert_eq!(de().day(now, now), "heute");
    // Sunday 23:30 CEST, only 23 hours later
    assert_eq!(de().day(ts("2026-03-29T21:30:00Z"), now), "morgen");
    // Monday 00:30 CEST, exactly 24 hours later but the day after tomorrow
    assert_eq!(de().day(ts("2026-03-29T22:30:00Z"), now), "Mo., 30. März");

    // Saturday 23:30 CEST
    let now = ts("2026-10-24T21:30:00Z");
    // Sunday 23:30 CET, 25 hours later
    assert_eq!(de().day(ts("2026-10-25T22:30:00Z"), now), "morgen");
    assert_eq!(en().day(ts("2026-10-25T22:30:00Z"), now), "tomorrow");
    // Friday 00:30 CEST
    assert_eq!(de().day(ts("2026-10-22T22:30:00Z"), now), "gestern");
    assert_eq!(en().day(ts("2026-10-22T22:30:00Z"), now), "yesterday");
    assert_eq!(en().day(now, now), "today");
}

#[test]
fn relative_times_in_both_languages() {
    let now = ts("2026-03-02T12:00:00Z");
    let cases = [
        (30, "jetzt", "now"),
        (-30, "jetzt", "now"),
        (4 * 60 + 59, "in 4 Min.", "in 4 min"),
        (-5 * 60, "vor 5 Min.", "5 min ago"),
        (59 * 60 + 59, "in 59 Min.", "in 59 min"),
        (2 * 3600, "in 2 Std.", "in 2 h"),
        (-3 * 3600 - 59, "vor 3 Std.", "3 h ago"),
        (86_400, "in einem Tag", "in 1 day"),
        (-86_400, "vor einem Tag", "1 day ago"),
        (-3 * 86_400, "vor 3 Tagen", "3 days ago"),
    ];
    for (seconds, german, english) in cases {
        let at = plus(now, seconds);
        assert_eq!(de().relative(at, now), german, "{seconds} s");
        assert_eq!(en().relative(at, now), english, "{seconds} s");
    }
}

#[test]
fn relative_time_across_daylight_saving_change_is_elapsed_time() {
    // 01:30 CET to 03:30 CEST is one hour
    let now = ts("2026-03-29T00:30:00Z");
    assert_eq!(de().relative(ts("2026-03-29T01:30:00Z"), now), "in 1 Std.");
}
