//! request and response types of the admin API, used by the server and the web frontend

use std::fmt;

use serde::{Deserialize, Serialize};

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

    pub fn user(name: &str) -> String {
        format!("{USERS}/{name}")
    }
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
            Self::Internal => "internal server error",
            Self::Unknown => "unknown error",
        }
    }
}
