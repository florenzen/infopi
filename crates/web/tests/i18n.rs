// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use fluent_syntax::ast::{Entry, Expression, InlineExpression, Pattern, PatternElement};
use infokiosk_protocol::Language;
use infokiosk_web::i18n::{LANGUAGES, ftl_source, text};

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
    }
}

fn inline_variables(inline: &InlineExpression<&str>, out: &mut BTreeSet<String>) {
    if let InlineExpression::VariableReference { id } = inline {
        out.insert(id.name.to_owned());
    }
}

#[test]
fn both_languages_have_the_same_messages_and_variables() {
    assert_eq!(messages(Language::De), messages(Language::En));
}

/// the keys passed to `t` and `t_with` in the source
fn used_keys() -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    for entry in std::fs::read_dir(dir).unwrap() {
        let source = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        for call in [".t(", ".t_with("] {
            for (start, _) in source.match_indices(call) {
                let rest = source[start + call.len()..].trim_start();
                if let Some(rest) = rest.strip_prefix('"') {
                    keys.insert(rest[..rest.find('"').unwrap()].to_owned());
                }
            }
        }
    }
    keys
}

#[test]
fn every_key_in_the_source_exists() {
    let keys = used_keys();
    assert!(keys.contains("app-title"), "the scan finds keys: {keys:?}");
    let messages = messages(Language::De);
    for key in keys {
        assert!(messages.contains_key(&key), "missing message {key:?}");
    }
}

#[test]
fn formats_with_variables() {
    for language in LANGUAGES {
        let mut args = fluent_bundle::FluentArgs::new();
        args.set("version", "1.2.3");
        args.set("api", 1);
        let text = text(language, "home-version", Some(&args));
        assert!(text.contains("1.2.3") && text.ends_with("v1"), "{text}");
    }
}

#[test]
fn rate_limit_message_has_singular_and_plural() {
    let format = |language, minutes: u64| {
        let mut args = fluent_bundle::FluentArgs::new();
        args.set("minutes", minutes);
        text(language, "error-rate-limited", Some(&args))
    };
    assert!(format(Language::De, 1).contains("1 Minute "));
    assert!(format(Language::De, 15).contains("15 Minuten "));
    assert!(format(Language::En, 1).contains("1 minute."));
    assert!(format(Language::En, 15).contains("15 minutes."));
}
