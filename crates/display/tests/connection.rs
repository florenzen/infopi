// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod common;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use common::snapshot;
use infokiosk_display::connection::{self, Options};
use infokiosk_display::state::Update;
use infokiosk_protocol::{DisplayEvent, VersionMismatch, paths};
use tempfile::TempDir;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;
use tokio::time::timeout;

const TOKEN: &str = "good-token";
const WAIT: Duration = Duration::from_secs(5);

type Streams = Arc<Mutex<VecDeque<UnboundedReceiver<String>>>>;

/// A stand-in for the server: each accepted connection streams whatever the test sends
/// through the next prepared channel, and ends when the test drops its sender.
struct Server {
    base: String,
    streams: Streams,
}

impl Server {
    async fn start() -> Self {
        let streams = Streams::default();
        let router = axum::Router::new()
            .route(paths::EVENTS, axum::routing::get(events))
            .with_state(streams.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self { base, streams }
    }

    /// the stream for the next connection
    fn next_stream(&self) -> UnboundedSender<String> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.streams.lock().unwrap().push_back(receiver);
        sender
    }
}

async fn events(State(streams): State<Streams>, headers: HeaderMap) -> Response {
    if headers.get("authorization").and_then(|v| v.to_str().ok())
        != Some(&format!("Bearer {TOKEN}"))
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(receiver) = streams.lock().unwrap().pop_front() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let body = futures_util::stream::unfold(receiver, |mut receiver| async move {
        let text = receiver.recv().await?;
        Some((Ok::<_, std::io::Error>(text), receiver))
    });
    (
        [("content-type", "text/event-stream")],
        Body::from_stream(body),
    )
        .into_response()
}

fn sse(event: &DisplayEvent) -> String {
    format!("event: {}\ndata: {}\n\n", event.name(), event.data())
}

struct Client {
    dir: TempDir,
    updates: UnboundedReceiver<Update>,
    task: JoinHandle<()>,
}

impl Client {
    fn start(server: &Server, token: &str) -> Self {
        let dir = TempDir::new().unwrap();
        let token_file = dir.path().join("display-token");
        std::fs::write(&token_file, format!("{token}\n")).unwrap();
        let options = Options {
            min_backoff: Duration::from_millis(10),
            max_backoff: Duration::from_millis(50),
            idle_timeout: Duration::from_millis(300),
            ..Options::new(server.base.clone(), token_file)
        };
        let (sender, updates) = mpsc::unbounded_channel();
        let task = tokio::spawn(connection::run(options, sender));
        Self { dir, updates, task }
    }

    async fn next(&mut self) -> Update {
        timeout(WAIT, self.updates.recv())
            .await
            .expect("an update within the timeout")
            .expect("the connection task keeps running")
    }
}

#[tokio::test]
async fn follows_the_stream() {
    let server = Server::start().await;
    let stream = server.next_stream();
    let mut client = Client::start(&server, TOKEN);

    let pane = snapshot().pages[0].panes[0].clone();
    stream
        .send(sse(&DisplayEvent::LayoutChanged(snapshot())))
        .unwrap();
    stream.send(": keep-alive\n\n".into()).unwrap();
    stream
        .send("event: from-the-future\ndata: {}\n\n".into())
        .unwrap();
    // split mid-event, as TCP may deliver it
    let update = sse(&DisplayEvent::PaneUpdated(pane.clone()));
    let (a, b) = update.split_at(update.len() / 2);
    stream.send(a.into()).unwrap();
    stream.send(b.into()).unwrap();

    assert_eq!(
        client.next().await,
        Update::Event(DisplayEvent::LayoutChanged(snapshot()))
    );
    assert_eq!(
        client.next().await,
        Update::Event(DisplayEvent::PaneUpdated(pane))
    );
}

#[tokio::test]
async fn retries_with_a_rejected_token_and_rereads_it() {
    let server = Server::start().await;
    let stream = server.next_stream();
    let mut client = Client::start(&server, "wrong");

    assert_eq!(client.next().await, Update::Lost);
    assert_eq!(client.next().await, Update::Lost);

    std::fs::write(client.dir.path().join("display-token"), TOKEN).unwrap();
    stream
        .send(sse(&DisplayEvent::LayoutChanged(snapshot())))
        .unwrap();
    loop {
        match client.next().await {
            Update::Lost => continue,
            update => {
                assert_eq!(
                    update,
                    Update::Event(DisplayEvent::LayoutChanged(snapshot()))
                );
                break;
            }
        }
    }
}

#[tokio::test]
async fn reconnects_after_the_stream_ends() {
    let server = Server::start().await;
    let first = server.next_stream();
    let second = server.next_stream();
    let mut client = Client::start(&server, TOKEN);

    first
        .send(sse(&DisplayEvent::LayoutChanged(snapshot())))
        .unwrap();
    assert!(matches!(client.next().await, Update::Event(_)));
    drop(first);
    assert_eq!(client.next().await, Update::Lost);

    let mut changed = snapshot();
    changed.pages.truncate(1);
    second
        .send(sse(&DisplayEvent::LayoutChanged(changed.clone())))
        .unwrap();
    assert_eq!(
        client.next().await,
        Update::Event(DisplayEvent::LayoutChanged(changed))
    );
}

#[tokio::test]
async fn a_silent_server_counts_as_lost() {
    let server = Server::start().await;
    let stream = server.next_stream();
    let mut client = Client::start(&server, TOKEN);

    stream
        .send(sse(&DisplayEvent::LayoutChanged(snapshot())))
        .unwrap();
    assert!(matches!(client.next().await, Update::Event(_)));
    // the sender stays open, so only the idle timeout ends the stream
    assert_eq!(client.next().await, Update::Lost);
    drop(stream);
}

#[tokio::test]
async fn reports_a_version_mismatch() {
    let server = Server::start().await;
    let stream = server.next_stream();
    let mut client = Client::start(&server, TOKEN);

    let mut newer = snapshot();
    newer.api_version = 2;
    stream
        .send(sse(&DisplayEvent::LayoutChanged(newer)))
        .unwrap();

    assert_eq!(
        client.next().await,
        Update::Incompatible(VersionMismatch {
            expected: 1,
            received: 2
        })
    );
}

#[tokio::test]
async fn invalid_data_drops_the_connection() {
    let server = Server::start().await;
    let stream = server.next_stream();
    let mut client = Client::start(&server, TOKEN);

    stream
        .send("event: pane-updated\ndata: nonsense\n\n".into())
        .unwrap();

    assert_eq!(client.next().await, Update::Lost);
}

#[tokio::test]
async fn stops_when_the_ui_is_gone() {
    let server = Server::start().await;
    let stream = server.next_stream();
    let client = Client::start(&server, TOKEN);

    drop(client.updates);
    stream
        .send(sse(&DisplayEvent::LayoutChanged(snapshot())))
        .unwrap();

    timeout(WAIT, client.task).await.unwrap().unwrap();
}
