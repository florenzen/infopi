// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::cell::Cell;

use gloo_net::http::{Request, RequestBuilder, Response};
use infokiosk_protocol::Language;
use infokiosk_protocol::admin::{
    AdminConfig, ApiError, ErrorCode, FieldError, GeneralSettings, LoginRequest, MovePage,
    MovePane, NewPane, NewUser, PageInput, PaneInput, PaneTypeInfo, PasswordChange, SearchResult,
    ServerInfo, SessionInfo, UserSummary, paths,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::i18n;

thread_local! {
    /// sent as Accept-Language, so the server's texts (field labels, validation errors) match the UI
    static LANGUAGE: Cell<Language> = const { Cell::new(Language::De) };
}

pub fn set_language(language: Language) {
    LANGUAGE.with(|cell| cell.set(language));
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// the server could not be reached or sent something unreadable
    Network,
    /// the server's own error, possibly naming invalid fields
    Api(ApiError),
}

impl Error {
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            Self::Network => None,
            Self::Api(error) => Some(error.code),
        }
    }

    /// the error of one form field
    pub fn field(&self, field: &str) -> Option<ErrorCode> {
        self.field_error(field).map(|error| error.code)
    }

    pub fn field_error(&self, field: &str) -> Option<&FieldError> {
        match self {
            Self::Network => None,
            Self::Api(error) => error.fields.iter().find(|error| error.field == field),
        }
    }
}

async fn send(request: RequestBuilder, body: Option<impl Serialize>) -> Result<Response, Error> {
    let language = i18n::code(LANGUAGE.with(Cell::get));
    let request = request.header("Accept-Language", language);
    let response = match body {
        Some(body) => {
            request
                .json(&body)
                .map_err(|_| Error::Network)?
                .send()
                .await
        }
        None => request.send().await,
    }
    .map_err(|_| Error::Network)?;
    if response.ok() {
        Ok(response)
    } else {
        // a proxy or the browser may answer without the server's JSON
        Err(match response.json::<ApiError>().await {
            Ok(error) => Error::Api(error),
            Err(_) => Error::Network,
        })
    }
}

async fn json<T: DeserializeOwned>(
    request: RequestBuilder,
    body: Option<impl Serialize>,
) -> Result<T, Error> {
    send(request, body)
        .await?
        .json()
        .await
        .map_err(|_| Error::Network)
}

pub async fn server_info() -> Result<ServerInfo, Error> {
    json(Request::get(paths::INFO), None::<()>).await
}

pub async fn session() -> Result<Option<SessionInfo>, Error> {
    json(Request::get(paths::SESSION), None::<()>).await
}

pub async fn login(username: String, password: String) -> Result<SessionInfo, Error> {
    let body = LoginRequest { username, password };
    json(Request::post(paths::LOGIN), Some(body)).await
}

pub async fn logout() -> Result<(), Error> {
    send(Request::post(paths::LOGOUT), None::<()>).await?;
    Ok(())
}

pub async fn change_password(current: String, new: String) -> Result<SessionInfo, Error> {
    let body = PasswordChange { current, new };
    json(Request::post(paths::PASSWORD), Some(body)).await
}

pub async fn users() -> Result<Vec<UserSummary>, Error> {
    json(Request::get(paths::USERS), None::<()>).await
}

pub async fn add_user(name: String, password: String) -> Result<UserSummary, Error> {
    json(
        Request::post(paths::USERS),
        Some(NewUser { name, password }),
    )
    .await
}

pub async fn remove_user(name: String) -> Result<(), Error> {
    send(Request::delete(&paths::user(&name)), None::<()>).await?;
    Ok(())
}

pub async fn config() -> Result<AdminConfig, Error> {
    json(Request::get(paths::CONFIG), None::<()>).await
}

pub async fn pane_types() -> Result<Vec<PaneTypeInfo>, Error> {
    json(Request::get(paths::PANE_TYPES), None::<()>).await
}

pub async fn search(pane_type: &str, field: &str, query: &str) -> Result<Vec<SearchResult>, Error> {
    json(
        Request::get(&paths::field_search(pane_type, field, query)),
        None::<()>,
    )
    .await
}

pub async fn time_zones() -> Result<Vec<String>, Error> {
    json(Request::get(paths::TIME_ZONES), None::<()>).await
}

pub async fn set_general(general: GeneralSettings) -> Result<AdminConfig, Error> {
    json(Request::put(paths::GENERAL), Some(general)).await
}

pub async fn add_page(input: PageInput) -> Result<AdminConfig, Error> {
    json(Request::post(paths::PAGES), Some(input)).await
}

pub async fn update_page(id: String, input: PageInput) -> Result<AdminConfig, Error> {
    json(Request::put(&paths::page(&id)), Some(input)).await
}

pub async fn remove_page(id: String) -> Result<AdminConfig, Error> {
    json(Request::delete(&paths::page(&id)), None::<()>).await
}

pub async fn move_page(id: String, index: usize) -> Result<AdminConfig, Error> {
    json(
        Request::post(&paths::page_move(&id)),
        Some(MovePage { index }),
    )
    .await
}

pub async fn add_pane(page: String, new: NewPane) -> Result<AdminConfig, Error> {
    json(Request::post(&paths::page_panes(&page)), Some(new)).await
}

pub async fn update_pane(id: String, input: PaneInput) -> Result<AdminConfig, Error> {
    json(Request::put(&paths::pane(&id)), Some(input)).await
}

pub async fn remove_pane(id: String) -> Result<AdminConfig, Error> {
    json(Request::delete(&paths::pane(&id)), None::<()>).await
}

pub async fn move_pane(id: String, target: MovePane) -> Result<AdminConfig, Error> {
    json(Request::post(&paths::pane_move(&id)), Some(target)).await
}
