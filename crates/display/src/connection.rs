use std::path::PathBuf;
use std::time::Duration;

use infokiosk_protocol::{DisplayEvent, EventError, Layout, SseParser, VersionMismatch, paths};
use reqwest::StatusCode;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time::{sleep, timeout};

use crate::calendar::RangeRequest;
use crate::state::Update;

#[derive(Debug, Clone)]
pub struct Options {
    /// base URL of the display API, e.g. `http://127.0.0.1:81`
    pub server: String,
    /// read again before each connection attempt, so a rotated token is picked up
    pub token_file: PathBuf,
    pub min_backoff: Duration,
    pub max_backoff: Duration,
    /// the server sends a keep-alive comment every 15 s
    pub idle_timeout: Duration,
}

impl Options {
    pub fn new(server: String, token_file: PathBuf) -> Self {
        Self {
            server,
            token_file,
            min_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(30),
            idle_timeout: Duration::from_secs(45),
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("cannot read the token file: {0}")]
    Token(std::io::Error),
    #[error("the server rejected the token")]
    Unauthorized,
    #[error("the server answered {0}")]
    Status(StatusCode),
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error("no data from the server for {0:?}")]
    Idle(Duration),
    #[error("the server closed the stream")]
    Closed,
    #[error(transparent)]
    InvalidEvent(EventError),
    #[error(transparent)]
    Incompatible(VersionMismatch),
    /// the UI is gone
    #[error("the receiver was dropped")]
    Shutdown,
    #[error("the answer is no calendar")]
    NotACalendar,
    #[error(transparent)]
    Json(serde_json::Error),
}

/// Follows the event stream and reports to `updates`, reconnecting with backoff.
/// Returns once the receiver is dropped.
pub async fn run(options: Options, updates: UnboundedSender<Update>) {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .build()
        .expect("the HTTP client builds with static settings");
    let mut backoff = options.min_backoff;
    loop {
        let mut connected = false;
        let failure = follow(&client, &options, &updates, &mut connected).await;
        let update = match failure {
            Failure::Shutdown => return,
            Failure::Incompatible(mismatch) => {
                tracing::error!("{mismatch}");
                backoff = options.max_backoff;
                Update::Incompatible(mismatch)
            }
            failure => {
                tracing::warn!("display API: {failure}");
                if connected {
                    backoff = options.min_backoff;
                }
                Update::Lost
            }
        };
        if updates.send(update).is_err() {
            return;
        }
        sleep(backoff).await;
        backoff = (backoff * 2).min(options.max_backoff);
    }
}

/// Asks the server to refresh the panes whose IDs arrive, until the sender is dropped.
/// The new data comes through the event stream like every other update.
pub async fn send_refreshes(options: Options, mut requests: UnboundedReceiver<String>) {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("the HTTP client builds with static settings");
    while let Some(id) = requests.recv().await {
        let token = match tokio::fs::read_to_string(&options.token_file).await {
            Ok(token) => token,
            Err(error) => {
                tracing::warn!("cannot read the token file: {error}");
                continue;
            }
        };
        let result = client
            .post(format!("{}{}", options.server, paths::pane_refresh(&id)))
            .bearer_auth(token.trim())
            .send()
            .await;
        match result {
            Ok(response) if response.status() == StatusCode::ACCEPTED => {
                tracing::info!(pane = id, "refresh requested");
            }
            Ok(response) => tracing::warn!(
                pane = id,
                "refresh: the server answered {}",
                response.status()
            ),
            Err(error) => tracing::warn!(pane = id, "refresh: {error}"),
        }
    }
}

/// Fetches the months the calendar views ask for and reports them to `updates`, until
/// either side is dropped.
pub async fn fetch_calendars(
    options: Options,
    mut requests: UnboundedReceiver<RangeRequest>,
    updates: UnboundedSender<Update>,
) {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("the HTTP client builds with static settings");
    while let Some(request) = requests.recv().await {
        let calendar = match fetch_calendar(&client, &options, &request).await {
            Ok(calendar) => Some(calendar),
            Err(error) => {
                tracing::warn!(
                    pane = request.pane,
                    "calendar {} to {}: {error}",
                    request.from,
                    request.to
                );
                None
            }
        };
        if updates
            .send(Update::CalendarRange(request, calendar))
            .is_err()
        {
            return;
        }
    }
}

async fn fetch_calendar(
    client: &reqwest::Client,
    options: &Options,
    request: &RangeRequest,
) -> Result<Box<infokiosk_protocol::Calendar>, Failure> {
    let token = tokio::fs::read_to_string(&options.token_file)
        .await
        .map_err(Failure::Token)?;
    let path = paths::pane_calendar(
        &request.pane,
        &request.from.to_string(),
        &request.to.to_string(),
    );
    let response = client
        .get(format!("{}{path}", options.server))
        .bearer_auth(token.trim())
        .send()
        .await?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::UNAUTHORIZED => return Err(Failure::Unauthorized),
        status => return Err(Failure::Status(status)),
    }
    match serde_json::from_str(&response.text().await?) {
        Ok(Layout::Calendar(calendar)) => Ok(calendar),
        Ok(_) => Err(Failure::NotACalendar),
        Err(error) => Err(Failure::Json(error)),
    }
}

async fn follow(
    client: &reqwest::Client,
    options: &Options,
    updates: &UnboundedSender<Update>,
    connected: &mut bool,
) -> Failure {
    let token = match tokio::fs::read_to_string(&options.token_file).await {
        Ok(token) => token,
        Err(error) => return Failure::Token(error),
    };
    let request = client
        .get(format!("{}{}", options.server, paths::EVENTS))
        .bearer_auth(token.trim())
        .send();
    let mut response = match request.await {
        Ok(response) => response,
        Err(error) => return error.into(),
    };
    match response.status() {
        StatusCode::OK => {}
        StatusCode::UNAUTHORIZED => return Failure::Unauthorized,
        status => return Failure::Status(status),
    }

    let mut parser = SseParser::default();
    loop {
        let chunk = match timeout(options.idle_timeout, response.chunk()).await {
            Err(_) => return Failure::Idle(options.idle_timeout),
            Ok(Err(error)) => return error.into(),
            Ok(Ok(None)) => return Failure::Closed,
            Ok(Ok(Some(chunk))) => chunk,
        };
        for message in parser.feed(&chunk) {
            let event = match DisplayEvent::parse(&message.event, &message.data) {
                Ok(event) => event,
                // newer servers may add events within the same API version
                Err(EventError::UnknownEvent(name)) => {
                    tracing::debug!("ignoring unknown display event {name:?}");
                    continue;
                }
                Err(error) => return Failure::InvalidEvent(error),
            };
            if let DisplayEvent::LayoutChanged(snapshot) = &event
                && let Err(mismatch) = snapshot.check_version()
            {
                return Failure::Incompatible(mismatch);
            }
            if !*connected {
                tracing::info!("connected to the display API");
                *connected = true;
            }
            if updates.send(Update::Event(event)).is_err() {
                return Failure::Shutdown;
            }
        }
    }
}
