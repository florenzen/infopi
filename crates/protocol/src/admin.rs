// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! request and response types of the admin API, used by the server and the web frontend

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::Language;

pub mod paths {
    pub const PREFIX: &str = "/api/v1/admin";
    pub const INFO: &str = "/api/v1/admin/info";
    pub const LOGIN: &str = "/api/v1/admin/login";
    pub const LOGOUT: &str = "/api/v1/admin/logout";
    /// `SessionInfo`, or `null` when not logged in
    pub const SESSION: &str = "/api/v1/admin/session";
    pub const PASSWORD: &str = "/api/v1/admin/password";
    pub const USERS: &str = "/api/v1/admin/users";
    /// the local CA's certificate, for installing on phones and laptops; outside the API
    pub const CA_CERT: &str = "/ca.crt";

    /// `AdminConfig`; changes answer with it too
    pub const CONFIG: &str = "/api/v1/admin/config";
    pub const GENERAL: &str = "/api/v1/admin/config/general";
    pub const PAGES: &str = "/api/v1/admin/config/pages";
    pub const PANE_TYPES: &str = "/api/v1/admin/pane-types";
    pub const TIME_ZONES: &str = "/api/v1/admin/time-zones";

    /// `GET` with `?q=`: `Vec<SearchResult>` for a search field
    pub fn field_search(pane_type: &str, field: &str, query: &str) -> String {
        format!(
            "{PANE_TYPES}/{pane_type}/fields/{field}/search?q={}",
            urlencode(query)
        )
    }

    fn urlencode(text: &str) -> String {
        text.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect()
    }

    pub fn user(name: &str) -> String {
        format!("{USERS}/{name}")
    }

    pub fn page(id: &str) -> String {
        format!("{PAGES}/{id}")
    }

    /// `POST` with `MovePage`
    pub fn page_move(id: &str) -> String {
        format!("{PAGES}/{id}/move")
    }

    /// `POST` with `NewPane` adds one
    pub fn page_panes(id: &str) -> String {
        format!("{PAGES}/{id}/panes")
    }

    pub fn pane(id: &str) -> String {
        format!("/api/v1/admin/config/panes/{id}")
    }

    /// `POST` with `MovePane`
    pub fn pane_move(id: &str) -> String {
        format!("/api/v1/admin/config/panes/{id}/move")
    }
}

/// seconds; the display client blanks the screen after this long without a touch
pub const BLANK_TIMEOUT_RANGE: std::ops::RangeInclusive<u32> = 10..=86_400;

/// `config.toml` as the admin app edits it; secret values are left out
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminConfig {
    pub general: GeneralSettings,
    pub pages: Vec<AdminPage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneralSettings {
    pub language: Language,
    /// IANA name, like `Europe/Berlin`
    pub time_zone: String,
    pub blank_timeout_seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminPage {
    pub id: String,
    pub title: String,
    pub enabled: bool,
    pub panes: Vec<AdminPane>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminPane {
    pub id: String,
    #[serde(rename = "type")]
    pub pane_type: String,
    /// the pane type's name if not set
    pub title: Option<String>,
    pub enabled: bool,
    pub settings: serde_json::Map<String, serde_json::Value>,
    /// keys of the secret fields that have a value; the values never leave the server
    pub secrets_set: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageInput {
    pub title: String,
    pub enabled: bool,
}

/// to this position among the pages, counted after taking it out
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovePage {
    pub index: usize,
}

/// to this position on this page, counted after taking it out
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovePane {
    pub page: String,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewPane {
    #[serde(rename = "type")]
    pub pane_type: String,
    #[serde(flatten)]
    pub pane: PaneInput,
}

/// Settings missing here are removed; secrets missing here are kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneInput {
    pub title: Option<String>,
    pub enabled: bool,
    pub settings: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    pub secrets: BTreeMap<String, SecretChange>,
}

/// Secrets are write-only: the admin app can set or clear them, never read them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SecretChange {
    Set(String),
    Clear,
}

impl fmt::Debug for SecretChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Set(_) => f.write_str("Set(..)"),
            Self::Clear => f.write_str("Clear"),
        }
    }
}

/// a registered pane type and the fields of its form, with texts in the request's language
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneTypeInfo {
    pub id: String,
    pub name: String,
    pub fields: Vec<FieldInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldInfo {
    pub key: String,
    pub label: String,
    pub kind: FieldKind,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum FieldKind {
    Text,
    /// http or https
    Url,
    Integer {
        min: i64,
        max: i64,
    },
    Select {
        options: Vec<String>,
    },
    /// a list of texts
    List,
    /// write-only, see [`SecretChange`]
    Secret,
    /// a list of tables with these fields, never secrets; errors name `key.index.field`
    Records {
        fields: Vec<FieldInfo>,
    },
    /// picked from what the server finds for a text, like a stop; stored as a table
    /// with `id` and `name`
    Search,
}

/// one hit of a search field
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResult {
    pub id: String,
    pub name: String,
    /// helps telling similar names apart, like the lines that stop there
    pub detail: String,
}

/// in characters
pub const MIN_PASSWORD_LENGTH: usize = 10;
/// in characters; bounds the work of hashing
pub const MAX_PASSWORD_LENGTH: usize = 256;

/// the server applies the same rules
pub fn password_problem(user: &str, password: &str) -> Option<ErrorCode> {
    let length = password.chars().count();
    if length < MIN_PASSWORD_LENGTH {
        Some(ErrorCode::PasswordTooShort)
    } else if length > MAX_PASSWORD_LENGTH {
        Some(ErrorCode::PasswordTooLong)
    } else if password.eq_ignore_ascii_case(user) {
        Some(ErrorCode::PasswordIsName)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    pub version: String,
    pub display_api_version: u32,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub username: String,
    /// until the password is changed, the session only allows changing it and logging out
    pub must_change: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasswordChange {
    pub current: String,
    pub new: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSummary {
    pub name: String,
    pub must_change: bool,
}

/// the new user has to change the password at the first login
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewUser {
    pub name: String,
    pub password: String,
}

// passwords stay out of logs and panic messages

impl fmt::Debug for LoginRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginRequest")
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for PasswordChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordChange").finish_non_exhaustive()
    }
}

impl fmt::Debug for NewUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewUser")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// The body of every error answer. The frontend shows a translated text for `code`;
/// `message` is the English fallback. `fields` names the invalid fields of the request,
/// so a form can show each error next to its field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldError>,
    /// with [`ErrorCode::RateLimited`]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_seconds: Option<u64>,
}

impl ApiError {
    pub fn new(code: ErrorCode) -> Self {
        Self {
            code,
            message: code.message().to_owned(),
            fields: Vec::new(),
            retry_after_seconds: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldError {
    /// dotted path such as `general.time_zone`
    pub field: String,
    pub code: ErrorCode,
    pub message: String,
}

impl FieldError {
    pub fn new(field: impl Into<String>, code: ErrorCode) -> Self {
        Self {
            field: field.into(),
            code,
            message: code.message().to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    /// no such endpoint
    NotFound,
    /// no session, or it expired
    Unauthorized,
    PasswordChangeRequired,
    ForbiddenOrigin,
    WrongCredentials,
    RateLimited,
    /// see the field errors
    Invalid,
    WrongPassword,
    PasswordTooShort,
    PasswordTooLong,
    PasswordIsName,
    PasswordUnchanged,
    InvalidUserName,
    UserExists,
    NoSuchUser,
    LastUser,
    PageNotEmpty,
    NoSuchPage,
    NoSuchPane,
    /// the source a search field asks did not answer
    SearchFailed,
    Internal,
    /// from a newer server
    #[serde(other)]
    Unknown,
}

impl ErrorCode {
    pub fn message(self) -> &'static str {
        match self {
            Self::NotFound => "no such endpoint",
            Self::Unauthorized => "not logged in",
            Self::PasswordChangeRequired => "the password has to be changed first",
            Self::ForbiddenOrigin => "request from a foreign origin",
            Self::WrongCredentials => "wrong user name or password",
            Self::RateLimited => "too many failed logins, try again later",
            Self::Invalid => "invalid input",
            Self::WrongPassword => "wrong password",
            Self::PasswordTooShort => "the password is too short",
            Self::PasswordTooLong => "the password is too long",
            Self::PasswordIsName => "the password must not be the user name",
            Self::PasswordUnchanged => "the new password must differ from the current one",
            Self::InvalidUserName => {
                "only lowercase letters, digits and hyphens, at most 32 characters"
            }
            Self::UserExists => "a user with this name exists already",
            Self::NoSuchUser => "no such user",
            Self::LastUser => "the last user cannot be removed",
            Self::PageNotEmpty => "only a page without panes can be removed",
            Self::NoSuchPage => "no such page",
            Self::NoSuchPane => "no such pane",
            Self::SearchFailed => "the search did not work, try again later",
            Self::Internal => "internal server error",
            Self::Unknown => "unknown error",
        }
    }
}
