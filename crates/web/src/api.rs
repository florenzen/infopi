use gloo_net::http::Request;
use infokiosk_protocol::admin::{ApiError, ServerInfo, paths};
use serde::de::DeserializeOwned;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// the server could not be reached or sent something unreadable
    Network,
    /// the server's own error, possibly naming invalid fields
    Api(ApiError),
}

async fn get<T: DeserializeOwned>(path: &str) -> Result<T, Error> {
    let response = Request::get(path)
        .send()
        .await
        .map_err(|_| Error::Network)?;
    if response.ok() {
        response.json().await.map_err(|_| Error::Network)
    } else {
        // a proxy or the browser may answer without the server's JSON
        Err(match response.json::<ApiError>().await {
            Ok(error) => Error::Api(error),
            Err(_) => Error::Network,
        })
    }
}

pub async fn server_info() -> Result<ServerInfo, Error> {
    get(paths::INFO).await
}
