// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

#![allow(dead_code, reason = "each test file uses a different part")]

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use infopi_protocol::{DisplayEvent, Layout, PaneView, Snapshot, SseMessage, SseParser};
use infopi_server::config::{CONFIG_FILE, ConfigStore, Secrets};
use infopi_server::http::HttpClient;
use infopi_server::runtime::{DisplayFeed, Options, Runtime};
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

pub fn calendar_pane(id: &str, url: &str) -> String {
    format!(
        "\n[[pages.panes]]\nid = \"{id}\"\ntype = \"calendar\"\n[[pages.panes.settings.calendars]]\nname = \"Test\"\nurl = \"{url}\"\n"
    )
}

/// an iCalendar feed with one weekly event, so every view range has occurrences
pub fn feed(title: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:{title}\r\nSUMMARY:{title}\r\n\
        DTSTART;VALUE=DATE:20260105\r\nDTEND;VALUE=DATE:20260106\r\nRRULE:FREQ=WEEKLY\r\n\
        END:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

pub fn clock_pane(id: &str) -> String {
    format!("\n[[pages.panes]]\nid = \"{id}\"\ntype = \"clock\"\n")
}

pub struct InfoPi {
    pub dir: TempDir,
    pub store: ConfigStore,
    pub secrets: watch::Sender<Arc<Secrets>>,
    pub runtime: Option<Runtime>,
    client: Arc<HttpClient>,
}

impl InfoPi {
    pub fn start(config: &str) -> Self {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join(CONFIG_FILE), config).unwrap();
        let store = ConfigStore::open(dir.path()).unwrap();
        let (secrets, _) = watch::channel(Arc::new(Secrets::default()));
        let mut infopi = Self {
            dir,
            store,
            secrets,
            runtime: None,
            client: Arc::new(HttpClient::new(Duration::ZERO)),
        };
        infopi.restart();
        infopi
    }

    /// with requests for URLs starting with `from` sent to `to`, see [`HttpClient::redirect`]
    pub fn start_redirected(config: &str, from: &str, to: &str) -> Self {
        let mut infopi = Self::start(config);
        infopi.client = Arc::new(HttpClient::new(Duration::ZERO).redirect(from, to));
        infopi.restart();
        infopi
    }

    /// stops all pane tasks and starts afresh, as after a server restart
    pub fn restart(&mut self) {
        self.runtime = None;
        let mut options = Options::new(self.dir.path().join("cache"));
        options.min_backoff = Duration::from_millis(50);
        options.max_backoff = Duration::from_millis(200);
        options.min_refresh_interval = Duration::from_millis(300);
        self.runtime = Some(
            Runtime::start(
                self.store.subscribe(),
                self.secrets.subscribe(),
                self.client.clone(),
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
        Layout::Timetable(_) => panic!("{} is a timetable", pane.instance_id.0),
        Layout::Calendar(_) => panic!("{} is a calendar", pane.instance_id.0),
        Layout::Departures(_) => panic!("{} is a departure list", pane.instance_id.0),
        Layout::Weather(_) => panic!("{} is a weather forecast", pane.instance_id.0),
    }
}

/// each event title once
pub fn titles(pane: &PaneView) -> Vec<&str> {
    let Layout::Calendar(calendar) = &pane.layout else {
        panic!("{} is no calendar", pane.instance_id.0);
    };
    let mut titles: Vec<_> = calendar.events.iter().map(|e| e.title.as_str()).collect();
    titles.sort_unstable();
    titles.dedup();
    titles
}

/// `None` also before the first data, while the pane shows the empty text layout
pub fn pane_titles(snapshot: &Snapshot, id: &str) -> Option<Vec<String>> {
    pane(snapshot, id)
        .filter(|p| matches!(p.layout, Layout::Calendar(_)))
        .map(|p| titles(p).into_iter().map(str::to_owned).collect())
}

/// minimal Server-Sent Events reader for the display API stream
pub struct EventReader {
    response: reqwest::Response,
    parser: SseParser,
    ready: VecDeque<SseMessage>,
}

impl EventReader {
    pub fn new(response: reqwest::Response) -> Self {
        Self {
            response,
            parser: SseParser::default(),
            ready: VecDeque::new(),
        }
    }

    pub async fn next(&mut self) -> DisplayEvent {
        loop {
            if let Some(message) = self.ready.pop_front() {
                return DisplayEvent::parse(&message.event, &message.data).unwrap();
            }
            let chunk = timeout(WAIT, self.response.chunk())
                .await
                .expect("an event within the timeout")
                .unwrap()
                .expect("stream stays open");
            self.ready.extend(self.parser.feed(&chunk));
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
