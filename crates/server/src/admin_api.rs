use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use infokiosk_protocol::API_VERSION;
use infokiosk_protocol::admin::{ApiError, ServerInfo, paths};

/// the admin API; mounted under [`paths::PREFIX`] by [`crate::admin_app`]
pub fn router() -> Router {
    Router::new()
        .route(&paths::INFO[paths::PREFIX.len()..], get(info))
        // JSON for the frontend's API client instead of the app's index page
        .fallback(|| async { error(StatusCode::NOT_FOUND, "no such endpoint") })
}

async fn info() -> Json<ServerInfo> {
    Json(ServerInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        display_api_version: API_VERSION,
    })
}

pub fn error(status: StatusCode, message: &str) -> Response {
    (
        status,
        Json(ApiError {
            message: message.to_owned(),
            fields: Vec::new(),
        }),
    )
        .into_response()
}
