// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! A test server for the admin app, with a clock the tests move forward,
//! and a minimal browser that keeps the session cookie and sends `Origin`.

#![allow(dead_code)]

use std::borrow::Cow;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use infokiosk_protocol::admin::{ApiError, ErrorCode, LoginRequest, SessionInfo, paths};
use infokiosk_server::admin_api::AdminState;
use infokiosk_server::admin_app::{self, Options};
use infokiosk_server::admin_config::ConfigAccess;
use infokiosk_server::auth::Clock;
use infokiosk_server::config::{ConfigStore, load_secrets};
use infokiosk_server::frontend::Assets;
use infokiosk_server::http::HttpClient;
use infokiosk_server::runtime::{self, DisplayFeed, Runtime};
use infokiosk_server::users::UserStore;
use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tempfile::TempDir;
use tokio::sync::watch;

pub const PASSWORD: &str = "correct horse battery";

pub struct TestClock(Mutex<SystemTime>);

impl TestClock {
    pub fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

impl Clock for TestClock {
    fn now(&self) -> SystemTime {
        *self.0.lock().unwrap()
    }
}

pub struct TestAssets(pub HashMap<&'static str, &'static [u8]>);

impl Assets for TestAssets {
    fn get(&self, path: &str) -> Option<Cow<'static, [u8]>> {
        self.0.get(path).map(|data| Cow::Borrowed(*data))
    }
}

pub fn no_assets() -> Arc<dyn Assets> {
    Arc::new(TestAssets(HashMap::new()))
}

pub struct Admin {
    pub dir: TempDir,
    pub clock: Arc<TestClock>,
    pub addr: SocketAddr,
    /// runs the panes of the config the tests change, like the server does
    pub runtime: Runtime,
}

impl Admin {
    pub async fn start() -> Self {
        Self::start_with(Options::default(), no_assets()).await
    }

    /// with this `config.toml` instead of the default one
    pub async fn with_config(config: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.toml"), config).unwrap();
        Self::start_in(dir, Options::default(), no_assets()).await
    }

    pub async fn start_with(options: Options, assets: Arc<dyn Assets>) -> Self {
        Self::start_in(tempfile::tempdir().unwrap(), options, assets).await
    }

    /// with requests for URLs starting with `from` sent to `to`, see [`HttpClient::redirect`]
    pub async fn start_redirected(from: &str, to: &str) -> Self {
        let client = HttpClient::new(Duration::ZERO).redirect(from, to);
        Self::start_full(
            tempfile::tempdir().unwrap(),
            Options::default(),
            no_assets(),
            Arc::new(client),
        )
        .await
    }

    async fn start_in(dir: TempDir, options: Options, assets: Arc<dyn Assets>) -> Self {
        Self::start_full(
            dir,
            options,
            assets,
            Arc::new(HttpClient::new(Duration::ZERO)),
        )
        .await
    }

    async fn start_full(
        dir: TempDir,
        options: Options,
        assets: Arc<dyn Assets>,
        client: Arc<HttpClient>,
    ) -> Self {
        let clock = Arc::new(TestClock(Mutex::new(SystemTime::now())));
        let (config, runtime) = config_and_runtime(dir.path());
        let addr = serve(dir.path(), clock.clone(), config, options, assets, client).await;
        Self {
            dir,
            clock,
            addr,
            runtime,
        }
    }

    pub fn feed(&self) -> DisplayFeed {
        self.runtime.feed()
    }

    /// another server on the same data directory, like after a restart
    pub async fn restart(&self) -> SocketAddr {
        let (config, _) = config_and_runtime(self.dir.path());
        serve(
            self.dir.path(),
            self.clock.clone(),
            config,
            Options::default(),
            no_assets(),
            Arc::new(HttpClient::new(Duration::ZERO)),
        )
        .await
    }

    pub fn users(&self) -> UserStore {
        UserStore::new(self.dir.path())
    }

    pub fn add_user(&self, name: &str, must_change: bool) {
        self.users().add(name, PASSWORD, must_change).unwrap();
    }

    pub fn browser(&self) -> Browser {
        Browser::new(self.addr)
    }

    pub fn session_files(&self) -> usize {
        std::fs::read_dir(self.dir.path().join("sessions"))
            .unwrap()
            .count()
    }
}

fn config_and_runtime(data_dir: &Path) -> (Arc<ConfigAccess>, Runtime) {
    let store = ConfigStore::open(data_dir).unwrap();
    let (secrets_tx, secrets) = watch::channel(Arc::new(load_secrets(data_dir).unwrap()));
    let runtime = Runtime::start(
        store.subscribe(),
        secrets,
        Arc::new(HttpClient::new(Duration::ZERO)),
        runtime::Options::new(data_dir.join("cache")),
    )
    .unwrap();
    let config = Arc::new(ConfigAccess::new(data_dir, store, secrets_tx));
    (config, runtime)
}

async fn serve(
    data_dir: &Path,
    clock: Arc<TestClock>,
    config: Arc<ConfigAccess>,
    options: Options,
    assets: Arc<dyn Assets>,
    client: Arc<HttpClient>,
) -> SocketAddr {
    let state = AdminState::open(data_dir, clock, config, client).unwrap();
    let router = admin_app::router(state, assets, options);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap()
    });
    addr
}

pub struct Browser {
    addr: SocketAddr,
    client: reqwest::Client,
    pub cookie: Option<String>,
    /// sent with every request that is not a GET; the server's own origin by default
    pub origin: Option<String>,
    pub language: Option<&'static str>,
}

impl Browser {
    fn new(addr: SocketAddr) -> Self {
        Self::from(addr, None)
    }

    /// connects from another loopback address, which the server sees as another client
    pub fn from(addr: SocketAddr, local: Option<IpAddr>) -> Self {
        Self {
            addr,
            client: reqwest::Client::builder()
                .local_address(local)
                .build()
                .unwrap(),
            cookie: None,
            // over plain HTTP in tests, but the server compares with https://<Host>
            origin: Some(format!("https://{addr}")),
            language: None,
        }
    }

    /// the same cookie, sent to another server
    pub fn to(&self, addr: SocketAddr) -> Self {
        Self {
            cookie: self.cookie.clone(),
            origin: Some(format!("https://{addr}")),
            ..Self::new(addr)
        }
    }

    pub async fn request(
        &mut self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> reqwest::Response {
        let mut request = self
            .client
            .request(method.clone(), format!("http://{}{path}", self.addr));
        if let Some(cookie) = &self.cookie {
            request = request.header("cookie", cookie);
        }
        if let Some(language) = self.language {
            request = request.header("accept-language", language);
        }
        if method != Method::GET
            && let Some(origin) = &self.origin
        {
            request = request.header("origin", origin);
        }
        if let Some(body) = body {
            request = request
                .header("content-type", "application/json")
                .body(body.to_string());
        }
        let response = request.send().await.unwrap();
        if let Some(set) = response.headers().get("set-cookie") {
            let set = set.to_str().unwrap();
            let pair = set.split(';').next().unwrap();
            self.cookie = (!set.contains("Max-Age=0")).then(|| pair.to_owned());
        }
        response
    }

    pub async fn get(&mut self, path: &str) -> reqwest::Response {
        self.request(Method::GET, path, None).await
    }

    pub async fn post(&mut self, path: &str, body: impl Serialize) -> reqwest::Response {
        let body = serde_json::to_value(body).unwrap();
        self.request(Method::POST, path, Some(body)).await
    }

    pub async fn put(&mut self, path: &str, body: impl Serialize) -> reqwest::Response {
        let body = serde_json::to_value(body).unwrap();
        self.request(Method::PUT, path, Some(body)).await
    }

    pub async fn delete(&mut self, path: &str) -> reqwest::Response {
        self.request(Method::DELETE, path, None).await
    }

    pub async fn login(&mut self, username: &str, password: &str) -> reqwest::Response {
        let request = LoginRequest {
            username: username.to_owned(),
            password: password.to_owned(),
        };
        self.post(paths::LOGIN, request).await
    }

    /// `None` when not logged in
    pub async fn session(&mut self) -> Option<SessionInfo> {
        let response = self.get(paths::SESSION).await;
        assert_eq!(response.status(), StatusCode::OK);
        json(response).await
    }

    /// logs in with [`PASSWORD`] and checks that it worked
    pub async fn logged_in(mut self, username: &str) -> Self {
        let response = self.login(username, PASSWORD).await;
        assert_eq!(response.status(), StatusCode::OK);
        self
    }
}

pub async fn json<T: DeserializeOwned>(response: reqwest::Response) -> T {
    serde_json::from_slice(&response.bytes().await.unwrap()).unwrap()
}

/// asserts the status and the error code of an error answer, returns the error
pub async fn expect_error(
    response: reqwest::Response,
    status: StatusCode,
    code: ErrorCode,
) -> ApiError {
    assert_eq!(response.status(), status);
    let error: ApiError = json(response).await;
    assert_eq!(error.code, code, "{error:?}");
    error
}
