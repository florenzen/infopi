#![allow(dead_code, reason = "each test file uses a different part")]

use std::sync::Arc;
use std::time::Duration;

use infokiosk_protocol::{DisplayEvent, Layout, PaneView, Snapshot};
use infokiosk_server::config::{CONFIG_FILE, ConfigStore, Secrets};
use infokiosk_server::http::HttpClient;
use infokiosk_server::runtime::{DisplayFeed, Options, Runtime};
use tempfile::TempDir;
use tokio::sync::watch;
use tokio::time::timeout;

pub const WAIT: Duration = Duration::from_secs(5);

/// one page `home` holding the given `[[pages.panes]]` tables
pub fn config(panes: &str) -> String {
    format!(
        r#"version = 1

[general]
language = "de"
time_zone = "Europe/Berlin"
blank_timeout_seconds = 300

[[pages]]
id = "home"
title = "Home"
{panes}"#
    )
}

pub fn demo_pane(id: &str, url: &str, interval_seconds: u32) -> String {
    format!(
        "\n[[pages.panes]]\nid = \"{id}\"\ntype = \"demo-http\"\nsettings = {{ url = \"{url}\", interval_seconds = {interval_seconds} }}\n"
    )
}

pub fn clock_pane(id: &str) -> String {
    format!("\n[[pages.panes]]\nid = \"{id}\"\ntype = \"clock\"\n")
}

pub struct Kiosk {
    pub dir: TempDir,
    pub store: ConfigStore,
    pub secrets: watch::Sender<Arc<Secrets>>,
    pub runtime: Option<Runtime>,
}

impl Kiosk {
    pub fn start(config: &str) -> Self {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join(CONFIG_FILE), config).unwrap();
        let store = ConfigStore::open(dir.path()).unwrap();
        let (secrets, _) = watch::channel(Arc::new(Secrets::default()));
        let mut kiosk = Self {
            dir,
            store,
            secrets,
            runtime: None,
        };
        kiosk.restart();
        kiosk
    }

    /// stops all pane tasks and starts afresh, as after a server restart
    pub fn restart(&mut self) {
        self.runtime = None;
        let mut options = Options::new(self.dir.path().join("cache"));
        options.min_backoff = Duration::from_millis(50);
        options.max_backoff = Duration::from_millis(200);
        self.runtime = Some(
            Runtime::start(
                self.store.subscribe(),
                self.secrets.subscribe(),
                Arc::new(HttpClient::new(Duration::ZERO)),
                options,
            )
            .unwrap(),
        );
    }

    pub fn feed(&self) -> DisplayFeed {
        self.runtime.as_ref().unwrap().feed()
    }

    pub async fn wait_for(
        &self,
        what: &str,
        mut condition: impl FnMut(&Snapshot) -> bool,
    ) -> Arc<Snapshot> {
        let mut snapshots = self.feed().watch();
        let result = timeout(WAIT, snapshots.wait_for(|s| condition(s))).await;
        match result {
            Ok(snapshot) => snapshot.unwrap().clone(),
            Err(_) => panic!(
                "timed out waiting for {what}, last snapshot: {:#?}",
                self.feed().snapshot()
            ),
        }
    }
}

pub fn pane<'a>(snapshot: &'a Snapshot, id: &str) -> Option<&'a PaneView> {
    snapshot
        .pages
        .iter()
        .flat_map(|p| &p.panes)
        .find(|p| p.instance_id.0 == id)
}

pub fn lines(pane: &PaneView) -> Vec<&str> {
    match &pane.layout {
        Layout::Text { lines } => lines.iter().map(|l| l.text.as_str()).collect(),
    }
}

pub fn pane_lines(snapshot: &Snapshot, id: &str) -> Option<Vec<String>> {
    pane(snapshot, id).map(|p| lines(p).into_iter().map(str::to_owned).collect())
}

/// minimal Server-Sent Events reader for the display API stream
pub struct EventReader {
    response: reqwest::Response,
    buffer: String,
}

impl EventReader {
    pub fn new(response: reqwest::Response) -> Self {
        Self {
            response,
            buffer: String::new(),
        }
    }

    pub async fn next(&mut self) -> DisplayEvent {
        loop {
            if let Some(end) = self.buffer.find("\n\n") {
                let block: String = self.buffer.drain(..end + 2).collect();
                let mut name = None;
                let mut data = String::new();
                for line in block.lines() {
                    if let Some(value) = line.strip_prefix("event:") {
                        name = Some(value.trim_start().to_owned());
                    } else if let Some(value) = line.strip_prefix("data:") {
                        data.push_str(value.strip_prefix(' ').unwrap_or(value));
                    }
                }
                // keep-alive comments have no event name
                if let Some(name) = name {
                    return DisplayEvent::parse(&name, &data).unwrap();
                }
                continue;
            }
            let chunk = timeout(WAIT, self.response.chunk())
                .await
                .expect("an event within the timeout")
                .unwrap()
                .expect("stream stays open");
            self.buffer.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }

    pub async fn next_matching(
        &mut self,
        mut condition: impl FnMut(&DisplayEvent) -> bool,
    ) -> DisplayEvent {
        loop {
            let event = self.next().await;
            if condition(&event) {
                return event;
            }
        }
    }
}
