use gloo_net::http::{Request, RequestBuilder, Response};
use infokiosk_protocol::admin::{
    ApiError, ErrorCode, LoginRequest, NewUser, PasswordChange, ServerInfo, SessionInfo,
    UserSummary, paths,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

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
        match self {
            Self::Network => None,
            Self::Api(error) => error
                .fields
                .iter()
                .find(|error| error.field == field)
                .map(|error| error.code),
        }
    }
}

async fn send(request: RequestBuilder, body: Option<impl Serialize>) -> Result<Response, Error> {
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
