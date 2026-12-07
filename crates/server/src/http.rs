// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use reqwest::{RequestBuilder, Url};
use tokio::time::{Instant, sleep_until};

const TIMEOUT: Duration = Duration::from_secs(30);

/// Shared by all pane instances. Spaces requests to the same host, so several
/// instances of one pane type do not hammer a rate-limited API together.
#[derive(Debug)]
pub struct HttpClient {
    client: reqwest::Client,
    per_host: Duration,
    next_slot: Mutex<HashMap<String, Instant>>,
    redirects: Vec<(String, String)>,
}

impl HttpClient {
    pub fn new(per_host: Duration) -> Self {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .user_agent(concat!("infokiosk/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("TLS backend initializes");
        Self {
            client,
            per_host,
            next_slot: Mutex::new(HashMap::new()),
            redirects: Vec::new(),
        }
    }

    /// sends requests for URLs starting with `from` to `to` instead, so tests can put a
    /// mock in place of a source whose address is fixed
    #[must_use]
    pub fn redirect(mut self, from: &str, to: &str) -> Self {
        self.redirects.push((from.to_owned(), to.to_owned()));
        self
    }

    /// waits for the host's next free slot
    pub async fn get(&self, url: Url) -> RequestBuilder {
        let url = self.redirected(url);
        self.wait(&url).await;
        self.client.get(url)
    }

    /// waits for the host's next free slot
    pub async fn post(&self, url: Url) -> RequestBuilder {
        let url = self.redirected(url);
        self.wait(&url).await;
        self.client.post(url)
    }

    fn redirected(&self, url: Url) -> Url {
        self.redirects
            .iter()
            .find_map(|(from, to)| {
                let rest = url.as_str().strip_prefix(from.as_str())?;
                Url::parse(&format!("{to}{rest}")).ok()
            })
            .unwrap_or(url)
    }

    async fn wait(&self, url: &Url) {
        let host = url.host_str().unwrap_or_default().to_owned();
        let slot = {
            let mut next = self.next_slot.lock().expect("no panics while locked");
            let now = Instant::now();
            let slot = next.get(&host).map_or(now, |&s| s.max(now));
            next.insert(host, slot + self.per_host);
            slot
        };
        sleep_until(slot).await;
    }
}
