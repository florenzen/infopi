// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use infokiosk_protocol::admin::{ErrorCode, paths};

use crate::admin_api::{self, AdminState};
use crate::auth::origin_allowed;
use crate::frontend::{self, Assets};

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// origins besides the server's own that may send changing requests, like `http://localhost:8080`
    pub allowed_origins: Vec<String>,
    /// served as `/ca.crt`
    pub ca_cert: Option<PathBuf>,
}

/// Everything on the HTTPS listener: admin API, health check, CA certificate and the web
/// frontend. The frontend's files are public; the data comes from the API, which needs a session.
pub fn router(state: AdminState, assets: Arc<dyn Assets>, options: Options) -> Router {
    let allowed = Arc::new(options.allowed_origins);
    let ca_cert = Arc::new(options.ca_cert);
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route(paths::CA_CERT, get(move || serve_ca_cert(ca_cert.clone())))
        .nest(paths::PREFIX, admin_api::router(state))
        // other API paths get JSON too, not the app's index page; the wildcard needs a non-empty rest
        .route("/api", any(no_endpoint))
        .route("/api/", any(no_endpoint))
        .route("/api/{*rest}", any(no_endpoint))
        .fallback_service(frontend::router(assets))
        .layer(middleware::from_fn_with_state(allowed, check_origin))
}

async fn no_endpoint() -> Response {
    admin_api::error(StatusCode::NOT_FOUND, ErrorCode::NotFound)
}

async fn check_origin(
    State(allowed): State<Arc<Vec<String>>>,
    request: Request,
    next: Next,
) -> Response {
    if origin_allowed(request.method(), request.uri(), request.headers(), &allowed) {
        next.run(request).await
    } else {
        tracing::warn!(
            origin = ?request.headers().get(axum::http::header::ORIGIN),
            path = request.uri().path(),
            "request from a foreign origin refused"
        );
        admin_api::error(StatusCode::FORBIDDEN, ErrorCode::ForbiddenOrigin)
    }
}

async fn serve_ca_cert(path: Arc<Option<PathBuf>>) -> Response {
    let Some(path) = path.as_ref() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::fs::read(path).await {
        Ok(pem) => ([(CONTENT_TYPE, "application/x-x509-ca-cert")], pem).into_response(),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "CA certificate not readable");
            StatusCode::NOT_FOUND.into_response()
        }
    }
}
