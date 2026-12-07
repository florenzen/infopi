// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use infokiosk_protocol::{Layout, TextLine};

use crate::http::HttpClient;
use crate::pane::{FetchError, Field, Nothing, PaneType, Schedule, ViewContext};

pub struct Clock;

impl PaneType for Clock {
    const ID: &'static str = "clock";
    const NAME: &'static str = "pane-clock";
    const FIELDS: &'static [Field] = &[];

    type Settings = Nothing;
    type Secrets = Nothing;
    type Data = ();

    fn schedule(_settings: &Nothing) -> Schedule {
        Schedule {
            refresh: None,
            stale_after: None,
        }
    }

    async fn fetch(_: &Nothing, _: &Nothing, _: &HttpClient) -> Result<(), FetchError> {
        Ok(())
    }

    fn view(_: &Nothing, (): &(), ctx: &ViewContext) -> Layout {
        let line = |text| TextLine { text, detail: None };
        Layout::Text {
            lines: vec![
                line(ctx.locale.time(ctx.now)),
                line(ctx.locale.date(ctx.now)),
            ],
        }
    }
}
