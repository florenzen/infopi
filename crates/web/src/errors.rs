// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use infokiosk_protocol::admin::{ErrorCode, MAX_PASSWORD_LENGTH, MIN_PASSWORD_LENGTH};
use leptos::prelude::*;

use crate::api;
use crate::i18n::{I18n, use_i18n};

pub fn code_text(i18n: I18n, code: ErrorCode, retry_after_seconds: Option<u64>) -> String {
    match code {
        ErrorCode::NotFound => i18n.t("error-not-found"),
        ErrorCode::Unauthorized => i18n.t("error-unauthorized"),
        ErrorCode::PasswordChangeRequired => i18n.t("error-password-change-required"),
        ErrorCode::ForbiddenOrigin => i18n.t("error-forbidden-origin"),
        ErrorCode::WrongCredentials => i18n.t("error-wrong-credentials"),
        ErrorCode::RateLimited => {
            let minutes = retry_after_seconds.unwrap_or(60).div_ceil(60);
            i18n.t_with("error-rate-limited", [("minutes", minutes.into())])
        }
        ErrorCode::Invalid => i18n.t("error-invalid"),
        ErrorCode::WrongPassword => i18n.t("error-wrong-password"),
        ErrorCode::PasswordTooShort => i18n.t_with(
            "error-password-too-short",
            [("min", MIN_PASSWORD_LENGTH.into())],
        ),
        ErrorCode::PasswordTooLong => i18n.t_with(
            "error-password-too-long",
            [("max", MAX_PASSWORD_LENGTH.into())],
        ),
        ErrorCode::PasswordIsName => i18n.t("error-password-is-name"),
        ErrorCode::PasswordUnchanged => i18n.t("error-password-unchanged"),
        ErrorCode::InvalidUserName => i18n.t("error-invalid-user-name"),
        ErrorCode::UserExists => i18n.t("error-user-exists"),
        ErrorCode::NoSuchUser => i18n.t("error-no-such-user"),
        ErrorCode::LastUser => i18n.t("error-last-user"),
        ErrorCode::PageNotEmpty => i18n.t("error-page-not-empty"),
        ErrorCode::NoSuchPage => i18n.t("error-no-such-page"),
        ErrorCode::NoSuchPane => i18n.t("error-no-such-pane"),
        ErrorCode::SearchFailed => i18n.t("error-search-failed"),
        ErrorCode::Internal => i18n.t("error-internal"),
        ErrorCode::Unknown => i18n.t("error-unknown"),
    }
}

pub fn error_text(i18n: I18n, error: &api::Error) -> String {
    match error {
        api::Error::Network => i18n.t("error-network"),
        api::Error::Api(error) => code_text(i18n, error.code, error.retry_after_seconds),
    }
}

/// the error of a whole request
#[component]
pub fn ErrorText(error: api::Error) -> impl IntoView {
    let i18n = use_i18n();
    view! {
        <p class="error" role="alert">
            {move || error_text(i18n, &error)}
        </p>
    }
}

/// A form's error. Field errors go next to their fields; here only a hint to them,
/// and the errors that belong to no single field.
#[component]
pub fn FormError(#[prop(into)] error: Signal<Option<api::Error>>) -> impl IntoView {
    let i18n = use_i18n();
    move || {
        error.get().map(|error| {
            let unplaced: Vec<String> = match &error {
                api::Error::Api(e) => e
                    .fields
                    .iter()
                    .filter(|field| field.field.is_empty())
                    .map(|field| field.message.clone())
                    .collect(),
                api::Error::Network => Vec::new(),
            };
            view! {
                <p class="error" role="alert">
                    {error_text(i18n, &error)}
                    {unplaced
                        .into_iter()
                        .map(|text| {
                            view! {
                                " "
                                {text}
                            }
                        })
                        .collect_view()}
                </p>
            }
        })
    }
}

/// a field's error as the server sent it, already in the UI language
#[component]
pub fn ServerFieldError(
    #[prop(into)] error: Signal<Option<api::Error>>,
    #[prop(into)] field: String,
) -> impl IntoView {
    let i18n = use_i18n();
    move || {
        error
            .get()
            .and_then(|error| error.field_error(&field).cloned())
            .map(|field| {
                let text = match field.code {
                    ErrorCode::Invalid => field.message,
                    code => code_text(i18n, code, None),
                };
                view! { <span class="field-error">{text}</span> }
            })
    }
}

/// the error of one form field, from the server or checked in the browser
#[component]
pub fn FieldError(#[prop(into)] code: Signal<Option<ErrorCode>>) -> impl IntoView {
    let i18n = use_i18n();
    move || {
        code.get().map(|code| {
            view! { <span class="field-error">{code_text(i18n, code, None)}</span> }
        })
    }
}
