// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::time::Duration;

use fluent_bundle::FluentArgs;
use infokiosk_protocol::{Detail, Layout, TextLine};
use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::http::HttpClient;
use crate::pane::{FetchError, Field, FieldKind, PaneType, Schedule, ViewContext};

const MAX_LINES: usize = 20;
const DEFAULT_INTERVAL: u64 = 60;

/// shows the first lines of a text document; for tests and trying out the display
pub struct DemoHttp;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub url: String,
    #[serde(default = "default_interval")]
    pub interval_seconds: u64,
}

fn default_interval() -> u64 {
    DEFAULT_INTERVAL
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Secrets {
    /// sent as bearer token
    pub token: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Data {
    pub lines: Vec<String>,
}

impl PaneType for DemoHttp {
    const ID: &'static str = "demo-http";
    const NAME: &'static str = "pane-demo-http";
    const FIELDS: &'static [Field] = &[
        Field {
            key: "url",
            label: "demo-http-url",
            kind: FieldKind::Url,
            required: true,
        },
        Field {
            key: "interval_seconds",
            label: "demo-http-interval",
            kind: FieldKind::Integer {
                min: 1,
                max: 86_400,
            },
            required: false,
        },
        Field {
            key: "token",
            label: "demo-http-token",
            kind: FieldKind::Secret,
            required: false,
        },
    ];

    type Settings = Settings;
    type Secrets = Secrets;
    type Data = Data;

    fn schedule(settings: &Settings) -> Schedule {
        let refresh = Duration::from_secs(settings.interval_seconds);
        Schedule {
            refresh: Some(refresh),
            stale_after: Some(refresh * 3),
        }
    }

    async fn fetch(
        settings: &Settings,
        secrets: &Secrets,
        client: &HttpClient,
    ) -> Result<Data, FetchError> {
        let url = Url::parse(&settings.url).map_err(|e| FetchError::InvalidData(e.to_string()))?;
        let mut request = client.get(url).await;
        if let Some(token) = &secrets.token {
            request = request.bearer_auth(token);
        }
        let body = request.send().await?.error_for_status()?.text().await?;
        let lines = body
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .take(MAX_LINES)
            .map(str::to_owned)
            .collect();
        Ok(Data { lines })
    }

    fn view(_: &Settings, data: &Data, ctx: &ViewContext) -> Layout {
        let count = data.lines.len();
        let lines = data
            .lines
            .iter()
            .enumerate()
            .map(|(i, text)| {
                let mut args = FluentArgs::new();
                args.set("line", i + 1);
                args.set("count", count);
                TextLine {
                    text: text.clone(),
                    detail: Some(Detail {
                        title: text.clone(),
                        lines: vec![ctx.locale.text("demo-http-detail", Some(&args))],
                    }),
                }
            })
            .collect();
        Layout::Text { lines }
    }
}
