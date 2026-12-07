// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, Request, State};
use axum::http::StatusCode;
use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::{self, Stream, StreamExt};
use infokiosk_protocol::{DisplayEvent, InstanceId, Layout, Snapshot, paths};
use jiff::civil::{Date, DateTime};
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;

use crate::runtime::{AtError, DisplayFeed};
use crate::token::DisplayToken;

pub fn router(feed: DisplayFeed, token: Arc<DisplayToken>) -> Router {
    Router::new()
        .route(paths::SNAPSHOT, get(snapshot))
        .route(paths::EVENTS, get(events))
        .route(paths::PANE_REFRESH, post(refresh))
        .route(paths::PANE_CALENDAR, get(calendar))
        .route(paths::PANE_DEPARTURES, get(departures))
        .layer(middleware::from_fn_with_state(token, require_token))
        .with_state(feed)
}

async fn require_token(
    State(token): State<Arc<DisplayToken>>,
    request: Request,
    next: Next,
) -> Response {
    let authorized = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.as_bytes().strip_prefix(b"Bearer "))
        .is_some_and(|presented| token.matches(presented));
    if authorized {
        next.run(request).await
    } else {
        (StatusCode::UNAUTHORIZED, [(WWW_AUTHENTICATE, "Bearer")]).into_response()
    }
}

/// answers before the fetch; its result comes as a `pane-updated` event
async fn refresh(State(feed): State<DisplayFeed>, Path(id): Path<String>) -> StatusCode {
    if feed.refresh(&InstanceId(id)) {
        StatusCode::ACCEPTED
    } else {
        StatusCode::NOT_FOUND
    }
}

/// a year and a bit, the most the display asks for at once is a few months
const MAX_RANGE_DAYS: i32 = 400;

#[derive(Deserialize)]
struct Range {
    from: Date,
    to: Date,
}

async fn calendar(
    State(feed): State<DisplayFeed>,
    Path(id): Path<String>,
    Query(range): Query<Range>,
) -> Result<Json<Layout>, StatusCode> {
    let days = range
        .from
        .until(range.to)
        .map_err(|_| StatusCode::BAD_REQUEST)?
        .get_days();
    if !(1..=MAX_RANGE_DAYS).contains(&days) {
        return Err(StatusCode::BAD_REQUEST);
    }
    feed.range(InstanceId(id), range.from, range.to)
        .await
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

/// the display pages back and forth by hours, a day is plenty
const MAX_BACK: Duration = Duration::from_secs(12 * 60 * 60);
const MAX_AHEAD: Duration = Duration::from_secs(48 * 60 * 60);

#[derive(Deserialize)]
struct At {
    at: DateTime,
}

async fn departures(
    State(feed): State<DisplayFeed>,
    Path(id): Path<String>,
    Query(At { at }): Query<At>,
) -> Result<Json<Layout>, StatusCode> {
    match feed.at(InstanceId(id), at, MAX_BACK, MAX_AHEAD).await {
        Ok(layout @ Layout::Departures(_)) => Ok(Json(layout)),
        Ok(_) | Err(AtError::NotFound) => Err(StatusCode::NOT_FOUND),
        Err(AtError::OutOfRange) => Err(StatusCode::BAD_REQUEST),
        Err(AtError::Fetch(_)) => Err(StatusCode::BAD_GATEWAY),
    }
}

async fn snapshot(State(feed): State<DisplayFeed>) -> Json<Snapshot> {
    Json(Snapshot::clone(&feed.snapshot()))
}

/// Starts with the full snapshot as `layout-changed`, so a client that only
/// follows this stream cannot miss an update between snapshot and subscribe.
/// Ends when the runtime stops, otherwise a graceful shutdown would wait for it forever.
async fn events(
    State(feed): State<DisplayFeed>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let receiver = feed.subscribe();
    let mut snapshots = feed.watch();
    let runtime_stopped = async move { while snapshots.changed().await.is_ok() {} };
    let first = DisplayEvent::LayoutChanged(Snapshot::clone(&feed.snapshot()));
    let rest = stream::unfold((receiver, feed), |(mut receiver, feed)| async move {
        let event = match receiver.recv().await {
            Ok(event) => event,
            // Too slow to keep up: skip ahead to the full state. Resubscribing drops
            // the older buffered events, which would otherwise roll the client back.
            Err(RecvError::Lagged(_)) => {
                receiver = receiver.resubscribe();
                DisplayEvent::LayoutChanged(Snapshot::clone(&feed.snapshot()))
            }
            Err(RecvError::Closed) => return None,
        };
        Some((event, (receiver, feed)))
    });
    let events = stream::once(async { first })
        .chain(rest)
        .take_until(runtime_stopped)
        .map(|event| Ok(Event::default().event(event.name()).data(event.data())));
    Sse::new(events).keep_alive(KeepAlive::default())
}
