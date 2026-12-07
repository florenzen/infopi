// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod admin;

use std::collections::HashMap;
use std::fs;
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::Duration;

use admin::{Admin, PASSWORD, TestAssets, expect_error, json, no_assets};
use axum_server::tls_rustls::RustlsConfig;
use infokiosk_protocol::API_VERSION;
use infokiosk_protocol::admin::{ErrorCode, LoginRequest, ServerInfo, paths};
use infokiosk_server::admin_api::AdminState;
use infokiosk_server::admin_app::{self, Options};
use infokiosk_server::admin_config::ConfigAccess;
use infokiosk_server::auth::SystemClock;
use infokiosk_server::config::{ConfigStore, Secrets};
use infokiosk_server::frontend::Assets;
use infokiosk_server::http::HttpClient;
use infokiosk_server::tls;
use infokiosk_server::users::UserStore;
use reqwest::StatusCode;
use tokio::sync::watch;

const INDEX: &[u8] = b"<!DOCTYPE html><title>index</title>";
const SCRIPT: &[u8] = b"console.log(1)";

fn built() -> Arc<dyn Assets> {
    Arc::new(TestAssets(HashMap::from([
        ("index.html", INDEX),
        ("app-0123456789abcdef.js", SCRIPT),
        ("favicon.svg", b"<svg/>".as_slice()),
    ])))
}

async fn get(admin: &Admin, path: &str) -> reqwest::Response {
    reqwest::get(format!("http://{}{path}", admin.addr))
        .await
        .unwrap()
}

#[tokio::test]
async fn serves_the_api_over_https_with_the_dev_certificate() {
    let dir = tempfile::tempdir().unwrap();
    UserStore::new(dir.path())
        .add("admin", PASSWORD, false)
        .unwrap();
    let files = tls::dev_certificate(dir.path()).unwrap();
    let config = RustlsConfig::from_pem_file(&files.cert, &files.key)
        .await
        .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let store = ConfigStore::open(dir.path()).unwrap();
    let (secrets, _) = watch::channel(Arc::new(Secrets::default()));
    let access = Arc::new(ConfigAccess::new(dir.path(), store, secrets));
    let state = AdminState::open(
        dir.path(),
        Arc::new(SystemClock),
        access,
        Arc::new(HttpClient::new(Duration::ZERO)),
    )
    .unwrap();
    let router = admin_app::router(state, built(), Options::default());
    let server = axum_server::from_tcp_rustls(listener, config).unwrap();
    tokio::spawn(server.serve(router.into_make_service_with_connect_info::<SocketAddr>()));

    let cert = reqwest::Certificate::from_pem(&fs::read(&files.cert).unwrap()).unwrap();
    let client = reqwest::Client::builder()
        .tls_certs_only([cert])
        .build()
        .unwrap();
    for host in ["localhost", "127.0.0.1"] {
        let origin = format!("https://{host}:{port}");
        let response = client
            .post(format!("{origin}{}", paths::LOGIN))
            .header("origin", &origin)
            .header("content-type", "application/json")
            .body(
                serde_json::to_string(&LoginRequest {
                    username: "admin".to_owned(),
                    password: PASSWORD.to_owned(),
                })
                .unwrap(),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{host}");
        let cookie = response.headers()["set-cookie"].to_str().unwrap();
        let cookie = cookie.split(';').next().unwrap().to_owned();

        let response = client
            .get(format!("{origin}{}", paths::INFO))
            .header("cookie", cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{host}");
        let info: ServerInfo = json(response).await;
        assert_eq!(info.version, infokiosk_protocol::VERSION);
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
    let admin = Admin::start().await;
    for target in [
        "/api/v1/admin/nothing",
        "/api/v1/admin",
        "/api/v2/info",
        "/api/",
        "/api",
    ] {
        let response = get(&admin, target).await;
        assert_eq!(
            response.headers()["content-type"],
            "application/json",
            "{target}"
        );
        let error = expect_error(response, StatusCode::NOT_FOUND, ErrorCode::NotFound).await;
        assert_eq!(error.message, "no such endpoint");
        assert!(error.fields.is_empty());
    }
}

#[tokio::test]
async fn serves_the_frontend_files_without_a_session() {
    let admin = Admin::start_with(Options::default(), built()).await;

    let response = get(&admin, "/app-0123456789abcdef.js").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/javascript");
    assert_eq!(
        response.headers()["cache-control"],
        "public, max-age=31536000, immutable"
    );
    assert_eq!(response.bytes().await.unwrap(), SCRIPT);

    let response = get(&admin, "/favicon.svg").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "image/svg+xml");
    assert_eq!(response.headers()["cache-control"], "no-cache");

    let response = get(&admin, "/missing-0123456789abcdef.js").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn app_routes_get_the_index_page() {
    let admin = Admin::start_with(Options::default(), built()).await;
    for target in ["/", "/index.html", "/login", "/panes/clock/edit"] {
        let response = get(&admin, target).await;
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
    let admin = Admin::start_with(Options::default(), no_assets()).await;
    let response = get(&admin, "/").await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(response.text().await.unwrap().contains("just web-build"));

    let response = get(&admin, "/healthz").await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn serves_the_ca_certificate_without_a_session() {
    let admin = Admin::start().await;
    assert_eq!(
        get(&admin, paths::CA_CERT).await.status(),
        StatusCode::NOT_FOUND
    );

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ca.crt");
    fs::write(&path, "-----BEGIN CERTIFICATE-----\n").unwrap();
    let options = Options {
        ca_cert: Some(path),
        ..Options::default()
    };
    let admin = Admin::start_with(options, no_assets()).await;
    let response = get(&admin, paths::CA_CERT).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["content-type"],
        "application/x-x509-ca-cert"
    );
    assert_eq!(
        response.text().await.unwrap(),
        "-----BEGIN CERTIFICATE-----\n"
    );
}
