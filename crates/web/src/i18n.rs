// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};
use infokiosk_protocol::Language;
use leptos::prelude::*;

pub const LANGUAGES: [Language; 2] = [Language::De, Language::En];
const STORAGE_KEY: &str = "language";

pub fn ftl_source(language: Language) -> &'static str {
    match language {
        Language::De => include_str!("../locales/de/main.ftl"),
        Language::En => include_str!("../locales/en/main.ftl"),
    }
}

pub fn code(language: Language) -> &'static str {
    match language {
        Language::De => "de",
        Language::En => "en",
    }
}

fn bundle(language: Language) -> FluentBundle<FluentResource> {
    let resource = FluentResource::try_new(ftl_source(language).to_owned())
        .expect("the .ftl files are checked by tests");
    let mut bundle = FluentBundle::new(vec![code(language).parse().expect("valid language tag")]);
    // the marks would end up as invisible characters in the page
    bundle.set_use_isolating(false);
    bundle
        .add_resource(resource)
        .expect("the .ftl files are checked by tests");
    bundle
}

thread_local! {
    static BUNDLES: [FluentBundle<FluentResource>; 2] = LANGUAGES.map(bundle);
}

/// falls back to German, then to the key itself; debug builds panic instead, so tests catch it
pub fn text(language: Language, key: &str, args: Option<&FluentArgs>) -> String {
    BUNDLES.with(|bundles| {
        for bundle in [&bundles[language as usize], &bundles[Language::De as usize]] {
            if let Some(pattern) = bundle.get_message(key).and_then(|m| m.value()) {
                let mut errors = Vec::new();
                return bundle
                    .format_pattern(pattern, args, &mut errors)
                    .into_owned();
            }
        }
        debug_assert!(false, "missing message {key:?}");
        key.to_owned()
    })
}

/// the UI language, chosen by the user or taken from the browser
#[derive(Debug, Clone, Copy)]
pub struct I18n {
    pub language: RwSignal<Language>,
}

impl I18n {
    pub fn t(&self, key: &str) -> String {
        text(self.language.get(), key, None)
    }

    pub fn t_with<'a>(
        &self,
        key: &str,
        args: impl IntoIterator<Item = (&'a str, FluentValue<'a>)>,
    ) -> String {
        let args = FluentArgs::from_iter(args);
        text(self.language.get(), key, Some(&args))
    }

    pub fn set(&self, language: Language) {
        // before the signal, so requests it triggers already use the new language
        crate::api::set_language(language);
        self.language.set(language);
        if let Some(storage) = local_storage() {
            let _ = storage.set_item(STORAGE_KEY, code(language));
        }
    }
}

pub fn provide() {
    let language = stored_language()
        .or_else(browser_language)
        .unwrap_or_default();
    crate::api::set_language(language);
    provide_context(I18n {
        language: RwSignal::new(language),
    });
}

pub fn use_i18n() -> I18n {
    expect_context::<I18n>()
}

fn parse(tag: &str) -> Option<Language> {
    LANGUAGES
        .into_iter()
        .find(|&language| tag.split('-').next() == Some(code(language)))
}

fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

fn stored_language() -> Option<Language> {
    parse(&local_storage()?.get_item(STORAGE_KEY).ok()??)
}

fn browser_language() -> Option<Language> {
    let languages = web_sys::window()?.navigator().languages();
    languages
        .iter()
        .filter_map(|tag| tag.as_string())
        .find_map(|tag| parse(&tag))
}
