// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::sync::LazyLock;

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use infokiosk_protocol::Language;
use jiff::tz::TimeZone;
use jiff::{Timestamp, civil};

pub const LANGUAGES: [Language; 2] = [Language::De, Language::En];
pub const FALLBACK: Language = Language::De;

pub fn ftl_source(language: Language) -> &'static str {
    match language {
        Language::De => include_str!("../locales/de/main.ftl"),
        Language::En => include_str!("../locales/en/main.ftl"),
    }
}

fn tag(language: Language) -> &'static str {
    match language {
        Language::De => "de",
        Language::En => "en",
    }
}

struct Bundles {
    de: FluentBundle<FluentResource>,
    en: FluentBundle<FluentResource>,
}

impl Bundles {
    fn get(&self, language: Language) -> &FluentBundle<FluentResource> {
        match language {
            Language::De => &self.de,
            Language::En => &self.en,
        }
    }
}

// the files are compiled in, so a syntax error is a bug caught by the tests, not a runtime condition
static BUNDLES: LazyLock<Bundles> = LazyLock::new(|| Bundles {
    de: bundle(Language::De),
    en: bundle(Language::En),
});

fn bundle(language: Language) -> FluentBundle<FluentResource> {
    let resource = FluentResource::try_new(ftl_source(language).to_owned())
        .unwrap_or_else(|(_, errors)| panic!("{}/main.ftl: {errors:?}", tag(language)));
    let mut bundle = FluentBundle::new_concurrent(vec![tag(language).parse().expect("valid tag")]);
    // Unicode isolation marks only matter for mixed text directions and would end up in Slint labels
    bundle.set_use_isolating(false);
    bundle
        .add_resource(resource)
        .unwrap_or_else(|errors| panic!("{}/main.ftl: {errors:?}", tag(language)));
    bundle
}

/// see [`Locale::text`]
pub fn text(language: Language, key: &str, args: Option<&FluentArgs>) -> String {
    for language in [language, FALLBACK] {
        let bundle = BUNDLES.get(language);
        if let Some(pattern) = bundle.get_message(key).and_then(|m| m.value()) {
            let mut errors = Vec::new();
            let text = bundle.format_pattern(pattern, args, &mut errors);
            debug_assert!(errors.is_empty(), "{key}: {errors:?}");
            return text.into_owned();
        }
    }
    debug_assert!(false, "missing message {key}");
    key.to_owned()
}

/// A text to translate later, when the language is known, like a validation error
/// shown in the admin app. Displays in English, for logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub key: &'static str,
    pub args: Vec<(&'static str, String)>,
}

impl Message {
    pub fn new(key: &'static str) -> Self {
        Self {
            key,
            args: Vec::new(),
        }
    }

    pub fn with(mut self, name: &'static str, value: impl ToString) -> Self {
        self.args.push((name, value.to_string()));
        self
    }

    pub fn text(&self, language: Language) -> String {
        let mut args = FluentArgs::new();
        for (name, value) in &self.args {
            args.set(*name, value.as_str());
        }
        text(language, self.key, Some(&args))
    }
}

impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text(Language::En))
    }
}

/// language and time zone of one rendering, for all user-visible text
#[derive(Debug, Clone, PartialEq)]
pub struct Locale {
    pub language: Language,
    pub time_zone: TimeZone,
}

impl Locale {
    pub fn new(language: Language, time_zone: TimeZone) -> Self {
        Self {
            language,
            time_zone,
        }
    }

    /// Falls back to German, then to the key itself, so a missing translation
    /// shows up on screen instead of failing the whole view.
    pub fn text(&self, key: &str, args: Option<&FluentArgs>) -> String {
        text(self.language, key, args)
    }

    /// shorthand for a message with one variable
    pub fn text_with<'a>(
        &self,
        key: &str,
        name: &'static str,
        value: impl Into<FluentValue<'a>>,
    ) -> String {
        let mut args = FluentArgs::new();
        args.set(name, value);
        self.text(key, Some(&args))
    }

    /// 24-hour clock in both languages, like "14:05"
    pub fn time(&self, at: Timestamp) -> String {
        let local = at.to_zoned_datetime(self.time_zone.clone());
        format!("{:02}:{:02}", local.hour(), local.minute())
    }

    /// like [`Self::time`], for a time of day without a time zone
    pub fn clock_time(time: civil::Time) -> String {
        format!("{:02}:{:02}", time.hour(), time.minute())
    }

    /// like "Mo., 3. März"
    pub fn date(&self, at: Timestamp) -> String {
        self.calendar_date(at.to_zoned_datetime(self.time_zone.clone()).date())
    }

    /// like [`Self::date`], for a day without a time zone
    pub fn calendar_date(&self, local: civil::Date) -> String {
        let mut args = FluentArgs::new();
        args.set(
            "weekday",
            self.text_with(
                "weekday-short",
                "weekday",
                i64::from(local.weekday().to_monday_one_offset()),
            ),
        );
        args.set("day", local.day());
        args.set(
            "month",
            self.text_with("month-long", "month", i64::from(local.month())),
        );
        self.text("date-short", Some(&args))
    }

    /// Like "in 4 Min." or "vor 2 Std.". Rounds towards zero, as departure
    /// boards do: 4 min 59 s is still "in 4 Min.". Under a minute is "jetzt".
    pub fn relative(&self, at: Timestamp, now: Timestamp) -> String {
        let seconds = at.duration_since(now).as_secs();
        let minutes = seconds.abs() / 60;
        let (future, past, name, amount) = match minutes {
            0 => return self.text("time-now", None),
            1..60 => ("time-in-minutes", "time-minutes-ago", "minutes", minutes),
            60..1440 => ("time-in-hours", "time-hours-ago", "hours", minutes / 60),
            _ => ("time-in-days", "time-days-ago", "days", minutes / 1440),
        };
        self.text_with(if seconds > 0 { future } else { past }, name, amount)
    }

    /// "heute", "morgen", "gestern" or the date, by calendar day in the time zone
    pub fn day(&self, at: Timestamp, now: Timestamp) -> String {
        let day = at.to_zoned_datetime(self.time_zone.clone()).date();
        let today = now.to_zoned_datetime(self.time_zone.clone()).date();
        match today.until(day).map(|span| span.get_days()) {
            Ok(0) => self.text("day-today", None),
            Ok(1) => self.text("day-tomorrow", None),
            Ok(-1) => self.text("day-yesterday", None),
            _ => self.date(at),
        }
    }

    /// the time if `at` is today, otherwise prefixed with the day: "gestern, 14:05"
    pub fn moment(&self, at: Timestamp, now: Timestamp) -> String {
        let day = at.to_zoned_datetime(self.time_zone.clone()).date();
        let today = now.to_zoned_datetime(self.time_zone.clone()).date();
        if day == today {
            return self.time(at);
        }
        let mut args = FluentArgs::new();
        args.set("day", self.day(at, now));
        args.set("time", self.time(at));
        self.text("day-and-time", Some(&args))
    }
}
