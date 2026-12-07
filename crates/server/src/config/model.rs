// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use infokiosk_protocol::{InstanceId, Language, PageId};
use serde::{Deserialize, Serialize};

use super::migrate::CURRENT_VERSION;
use crate::locale::Message;

pub use infokiosk_protocol::admin::BLANK_TIMEOUT_RANGE;

// deny_unknown_fields everywhere: a typo in a hand-edited file is an error, not a silent default

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    pub general: General,
    #[serde(default)]
    pub pages: Vec<PageConfig>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct General {
    pub language: Language,
    pub time_zone: String,
    pub blank_timeout_seconds: u32,
}

/// display order is the order in the file
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageConfig {
    pub id: PageId,
    pub title: String,
    #[serde(default = "enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub panes: Vec<PaneInstance>,
}

/// display order within its page is the order in the file
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaneInstance {
    pub id: InstanceId,
    #[serde(rename = "type")]
    pub pane_type: String,
    /// the pane type's name if not set
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default = "enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub settings: toml::Table,
}

fn enabled() -> bool {
    true
}

/// keyed by pane instance; values are only ever read on the server
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secrets(pub BTreeMap<InstanceId, toml::Table>);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Users {
    #[serde(default)]
    pub users: Vec<User>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct User {
    pub name: String,
    /// argon2id in PHC string format
    pub password_hash: String,
    #[serde(default)]
    pub must_change: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    /// like `pages[1].panes[0].id`
    pub path: String,
    pub message: Message,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct ValidationErrors(pub Vec<FieldError>);

impl fmt::Display for ValidationErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, error) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{}: {}", error.path, error.message)?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Collector(Vec<FieldError>);

impl Collector {
    fn error(&mut self, path: impl Into<String>, message: Message) {
        self.0.push(FieldError {
            path: path.into(),
            message,
        });
    }

    fn id(&mut self, path: String, id: &str) {
        if !is_valid_id(id) {
            self.error(path, Message::new("config-invalid-id"));
        }
    }

    fn not_blank(&mut self, path: String, value: &str) {
        if value.trim().is_empty() {
            self.error(path, Message::new("config-empty"));
        }
    }

    fn finish(self) -> Result<(), ValidationErrors> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(ValidationErrors(self.0))
        }
    }
}

impl Config {
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = Collector::default();
        if self.version != CURRENT_VERSION {
            errors.error(
                "version",
                Message::new("config-version").with("version", CURRENT_VERSION),
            );
        }
        if jiff::tz::TimeZone::get(&self.general.time_zone).is_err() {
            errors.error(
                "general.time_zone",
                Message::new("config-unknown-time-zone"),
            );
        }
        if !BLANK_TIMEOUT_RANGE.contains(&self.general.blank_timeout_seconds) {
            errors.error(
                "general.blank_timeout_seconds",
                Message::new("config-integer-range")
                    .with("min", BLANK_TIMEOUT_RANGE.start())
                    .with("max", BLANK_TIMEOUT_RANGE.end()),
            );
        }

        let mut page_ids = HashSet::new();
        let mut pane_ids = HashSet::new();
        for (p, page) in self.pages.iter().enumerate() {
            errors.id(format!("pages[{p}].id"), &page.id.0);
            if !page_ids.insert(&page.id) {
                errors.error(
                    format!("pages[{p}].id"),
                    Message::new("config-duplicate-page-id"),
                );
            }
            errors.not_blank(format!("pages[{p}].title"), &page.title);
            for (i, pane) in page.panes.iter().enumerate() {
                let path = format!("pages[{p}].panes[{i}]");
                errors.id(format!("{path}.id"), &pane.id.0);
                // unique across pages: secrets and cache files are keyed by instance ID alone
                if !pane_ids.insert(&pane.id) {
                    errors.error(
                        format!("{path}.id"),
                        Message::new("config-duplicate-pane-id"),
                    );
                }
                if let Some(title) = &pane.title {
                    errors.not_blank(format!("{path}.title"), title);
                }
                match crate::pane::find(&pane.pane_type) {
                    Some(pane_type) => {
                        for (field, message) in pane_type.validate_settings(&pane.settings) {
                            errors.error(join(&format!("{path}.settings"), &field), message);
                        }
                    }
                    None if is_valid_id(&pane.pane_type) => {
                        errors.error(
                            format!("{path}.type"),
                            Message::new("config-unknown-pane-type"),
                        );
                    }
                    None => errors.id(format!("{path}.type"), &pane.pane_type),
                }
            }
        }
        errors.finish()
    }
}

impl Secrets {
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = Collector::default();
        for id in self.0.keys() {
            errors.id(format!("[{}]", id.0), &id.0);
        }
        errors.finish()
    }
}

impl Users {
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = Collector::default();
        let mut names = HashSet::new();
        for (u, user) in self.users.iter().enumerate() {
            errors.id(format!("users[{u}].name"), &user.name);
            if !names.insert(&user.name) {
                errors.error(
                    format!("users[{u}].name"),
                    Message::new("config-duplicate-user"),
                );
            }
            if !user.password_hash.starts_with("$argon2id$") {
                errors.error(
                    format!("users[{u}].password_hash"),
                    Message::new("config-not-argon2"),
                );
            }
        }
        errors.finish()
    }
}

fn join(path: &str, field: &str) -> String {
    if field.is_empty() {
        path.to_owned()
    } else {
        format!("{path}.{field}")
    }
}

/// IDs end up in file names (`cache/<id>.json`) and URLs, hence the narrow character set
pub fn is_valid_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// 12 random hex digits
pub fn new_id() -> String {
    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).expect("the OS random number generator is available");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
