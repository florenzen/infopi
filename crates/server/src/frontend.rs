// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::borrow::Cow;
use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};

/// the built web frontend's files, by path relative to its root
pub trait Assets: Send + Sync + 'static {
    fn get(&self, path: &str) -> Option<Cow<'static, [u8]>>;
}

/// `trunk build` output. Release builds embed it, so the binary needs no other files;
/// debug builds read it from disk and start without it.
#[derive(rust_embed::RustEmbed)]
#[folder = "../web/dist"]
// trunk's build lock file
#[exclude = ".trunk-lock"]
#[cfg_attr(debug_assertions, allow_missing = true)]
pub struct Embedded;

impl Assets for Embedded {
    fn get(&self, path: &str) -> Option<Cow<'static, [u8]>> {
        <Embedded as rust_embed::RustEmbed>::get(path).map(|file| file.data)
    }
}

/// Serves the frontend's files. Other paths without a file extension get `index.html`,
/// so the app's own routes work on reload.
pub fn router(assets: Arc<dyn Assets>) -> Router {
    Router::new().fallback(serve).with_state(assets)
}

const INDEX: &str = "index.html";

async fn serve(State(assets): State<Arc<dyn Assets>>, uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if !path.is_empty()
        && let Some(body) = assets.get(path)
    {
        let cache = if is_hashed(path) {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        return (
            [(CONTENT_TYPE, mime.as_ref()), (CACHE_CONTROL, cache)],
            body,
        )
            .into_response();
    }
    let last = path.rsplit('/').next().unwrap_or_default();
    if last.contains('.') {
        return StatusCode::NOT_FOUND.into_response();
    }
    match assets.get(INDEX) {
        Some(body) => (
            [
                (CONTENT_TYPE, "text/html; charset=utf-8"),
                (CACHE_CONTROL, "no-cache"),
            ],
            body,
        )
            .into_response(),
        None => (
            StatusCode::SERVICE_UNAVAILABLE,
            "the web frontend is not built, run `just web-build` in dev",
        )
            .into_response(),
    }
}

/// trunk names its output `<name>-<16 hex digits>.<ext>`, so such a file never changes
fn is_hashed(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.strip_suffix("_bg").unwrap_or(stem);
    stem.rsplit_once('-')
        .is_some_and(|(_, hash)| hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
}
