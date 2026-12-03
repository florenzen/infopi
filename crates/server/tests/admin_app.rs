use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use axum_server::tls_rustls::RustlsConfig;
use infokiosk_protocol::API_VERSION;
use infokiosk_protocol::admin::{ApiError, ServerInfo, paths};
use infokiosk_server::admin_app;
use infokiosk_server::frontend::Assets;
use infokiosk_server::tls;
use reqwest::StatusCode;

const INDEX: &[u8] = b"<!DOCTYPE html><title>index</title>";
const SCRIPT: &[u8] = b"console.log(1)";

struct TestAssets(HashMap<&'static str, &'static [u8]>);

impl Assets for TestAssets {
    fn get(&self, path: &str) -> Option<Cow<'static, [u8]>> {
        self.0.get(path).map(|data| Cow::Borrowed(*data))
    }
}

fn built() -> Arc<dyn Assets> {
    Arc::new(TestAssets(HashMap::from([
        ("index.html", INDEX),
        ("app-0123456789abcdef.js", SCRIPT),
        ("favicon.svg", b"<svg/>".as_slice()),
    ])))
}

/// serves the admin app over plain HTTP on a free port, returns its base URL
async fn serve(assets: Arc<dyn Assets>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, admin_app::router(assets))
            .await
            .unwrap()
    });
    base
}

async fn get(url: &str) -> reqwest::Response {
    reqwest::get(url).await.unwrap()
}

#[tokio::test]
async fn serves_the_api_over_https_with_the_dev_certificate() {
    let dir = tempfile::tempdir().unwrap();
    let files = tls::dev_certificate(dir.path()).unwrap();
    let config = RustlsConfig::from_pem_file(&files.cert, &files.key)
        .await
        .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = axum_server::from_tcp_rustls(listener, config).unwrap();
    tokio::spawn(server.serve(admin_app::router(built()).into_make_service()));

    let cert = reqwest::Certificate::from_pem(&fs::read(&files.cert).unwrap()).unwrap();
    let client = reqwest::Client::builder()
        .tls_certs_only([cert])
        .build()
        .unwrap();
    for host in ["localhost", "127.0.0.1"] {
        let response = client
            .get(format!("https://{host}:{port}{}", paths::INFO))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{host}");
        let info: ServerInfo = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(info.display_api_version, API_VERSION);
    }

    let response = client
        .get(format!("https://localhost:{port}/healthz"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.text().await.unwrap(), "ok");
}

#[test]
fn dev_certificate_is_created_once_with_a_private_key() {
    let dir = tempfile::tempdir().unwrap();
    let first = tls::dev_certificate(dir.path()).unwrap();
    let cert = fs::read(&first.cert).unwrap();
    let key = fs::read(&first.key).unwrap();
    let mode = fs::metadata(&first.key).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let second = tls::dev_certificate(dir.path()).unwrap();
    assert_eq!(fs::read(&second.cert).unwrap(), cert);
    assert_eq!(fs::read(&second.key).unwrap(), key);
}

#[tokio::test]
async fn unknown_api_paths_get_json_errors() {
    let base = serve(built()).await;
    for target in [
        "/api/v1/admin/nothing",
        "/api/v1/admin",
        "/api/v2/info",
        "/api/",
    ] {
        let response = get(&format!("{base}{target}")).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{target}");
        assert_eq!(
            response.headers()["content-type"],
            "application/json",
            "{target}"
        );
        let error: ApiError = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
        assert_eq!(error.message, "no such endpoint");
        assert!(error.fields.is_empty());
    }
}

#[tokio::test]
async fn serves_the_frontend_files() {
    let base = serve(built()).await;

    let response = get(&format!("{base}/app-0123456789abcdef.js")).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/javascript");
    assert_eq!(
        response.headers()["cache-control"],
        "public, max-age=31536000, immutable"
    );
    assert_eq!(response.bytes().await.unwrap(), SCRIPT);

    let response = get(&format!("{base}/favicon.svg")).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "image/svg+xml");
    assert_eq!(response.headers()["cache-control"], "no-cache");

    let response = get(&format!("{base}/missing-0123456789abcdef.js")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn app_routes_get_the_index_page() {
    let base = serve(built()).await;
    for target in ["/", "/index.html", "/settings", "/panes/clock/edit"] {
        let response = get(&format!("{base}{target}")).await;
        assert_eq!(response.status(), StatusCode::OK, "{target}");
        assert!(
            response.headers()["content-type"]
                .to_str()
                .unwrap()
                .starts_with("text/html"),
            "{target}"
        );
        assert_eq!(response.headers()["cache-control"], "no-cache", "{target}");
        assert_eq!(response.bytes().await.unwrap(), INDEX, "{target}");
    }
}

#[tokio::test]
async fn says_so_when_the_frontend_is_not_built() {
    let base = serve(Arc::new(TestAssets(HashMap::new()))).await;
    let response = get(&format!("{base}/")).await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(response.text().await.unwrap().contains("just web"));

    let response = get(&format!("{base}{}", paths::INFO)).await;
    assert_eq!(response.status(), StatusCode::OK);
}
