use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{any, get};
use infokiosk_protocol::admin::paths;

use crate::admin_api;
use crate::frontend::{self, Assets};

/// everything on the HTTPS listener: admin API, health check and the web frontend
pub fn router(assets: Arc<dyn Assets>) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .nest(paths::PREFIX, admin_api::router())
        // other API paths get JSON too, not the app's index page; the wildcard needs a non-empty rest
        .route("/api", any(no_endpoint))
        .route("/api/", any(no_endpoint))
        .route("/api/{*rest}", any(no_endpoint))
        .fallback_service(frontend::router(assets))
}

async fn no_endpoint() -> Response {
    admin_api::error(StatusCode::NOT_FOUND, "no such endpoint")
}
