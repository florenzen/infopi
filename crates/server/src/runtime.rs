// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use infokiosk_protocol::{
    DisplayEvent, DisplaySettings, InstanceId, Layout, Page, PaneStatus, PaneView, Snapshot,
    TextLine,
};
use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, sleep_until};
use tracing::{info, warn};

use crate::config::{Config, PaneInstance, Secrets, create_private_dir, write_atomic};
use crate::http::HttpClient;
use crate::locale::Locale;
use crate::pane::{self, FetchError, Instance, ViewContext};

const CACHE_MODE: u32 = 0o600;
const EVENT_BUFFER: usize = 64;
/// data fetched for another time is used again this long, so paging back and forth
/// does not ask the source each time
const AT_CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct Options {
    pub cache_dir: PathBuf,
    /// first retry after a failed fetch, doubling up to `max_backoff`
    pub min_backoff: Duration,
    pub max_backoff: Duration,
    /// a refresh asked for sooner after the last fetch waits until then, so tapping
    /// the button repeatedly does not hammer the data source
    pub min_refresh_interval: Duration,
}

impl Options {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self {
            cache_dir,
            min_backoff: Duration::from_secs(10),
            max_backoff: Duration::from_secs(15 * 60),
            min_refresh_interval: Duration::from_secs(30),
        }
    }
}

/// what the display API serves; cheap to clone
#[derive(Debug, Clone)]
pub struct DisplayFeed {
    snapshot: watch::Receiver<Arc<Snapshot>>,
    events: broadcast::Sender<DisplayEvent>,
    refresh: mpsc::UnboundedSender<InstanceId>,
    ranges: mpsc::UnboundedSender<RangeQuery>,
    targets: mpsc::UnboundedSender<TargetQuery>,
    client: Arc<HttpClient>,
    fetched_at: Arc<Mutex<HashMap<AtKey, (Instant, serde_json::Value)>>>,
}

/// the instance, by generation since its settings may change, and the time asked for
type AtKey = (InstanceId, u64, Timestamp);

/// a running pane instance and what its views need
struct Target {
    generation: u64,
    instance: Arc<dyn Instance>,
    locale: Locale,
}

struct TargetQuery {
    id: InstanceId,
    reply: oneshot::Sender<Option<Target>>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AtError {
    #[error("no such pane, or it only shows the present")]
    NotFound,
    #[error("too far from now")]
    OutOfRange,
    #[error(transparent)]
    Fetch(#[from] FetchError),
}

struct RangeQuery {
    id: InstanceId,
    from: Date,
    to: Date,
    reply: oneshot::Sender<Option<Layout>>,
}

impl DisplayFeed {
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.snapshot.borrow().clone()
    }

    pub fn watch(&self) -> watch::Receiver<Arc<Snapshot>> {
        self.snapshot.clone()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DisplayEvent> {
        self.events.subscribe()
    }

    /// `false` when no shown pane with this ID can be refreshed
    pub fn refresh(&self, id: &InstanceId) -> bool {
        let refreshable = self
            .snapshot()
            .pages
            .iter()
            .flat_map(|page| &page.panes)
            .any(|pane| &pane.instance_id == id && pane.status.refreshable);
        refreshable && self.refresh.send(id.clone()).is_ok()
    }

    /// the pane's layout for the days `from` until before `to`; `None` when the pane
    /// has no such view or no data yet
    pub async fn range(&self, id: InstanceId, from: Date, to: Date) -> Option<Layout> {
        let (reply, answer) = oneshot::channel();
        self.ranges
            .send(RangeQuery {
                id,
                from,
                to,
                reply,
            })
            .ok()?;
        answer.await.ok().flatten()
    }

    /// The pane's layout from `at` on, a local time in the kiosk's time zone, fetched
    /// now. Only for times from `back` before now until `ahead` after it.
    pub async fn at(
        &self,
        id: InstanceId,
        at: DateTime,
        back: Duration,
        ahead: Duration,
    ) -> Result<Layout, AtError> {
        let (reply, answer) = oneshot::channel();
        self.targets
            .send(TargetQuery {
                id: id.clone(),
                reply,
            })
            .map_err(|_| AtError::NotFound)?;
        let target = answer.await.ok().flatten().ok_or(AtError::NotFound)?;
        let now = Timestamp::now();
        let at = at
            .to_zoned_datetime(target.locale.time_zone.clone())
            .map_err(|_| AtError::OutOfRange)?
            .timestamp();
        let distance = now.duration_since(at);
        if distance > jiff::SignedDuration::try_from(back).unwrap_or_default()
            || -distance > jiff::SignedDuration::try_from(ahead).unwrap_or_default()
        {
            return Err(AtError::OutOfRange);
        }

        let key = (id.clone(), target.generation, at);
        let cached = {
            let mut fetched = self.fetched_at.lock().expect("no panics while locked");
            fetched.retain(|_, (when, _)| when.elapsed() < AT_CACHE_TTL);
            fetched.get(&key).map(|(_, data)| data.clone())
        };
        let data = match cached {
            Some(data) => data,
            None => {
                let data = target
                    .instance
                    .fetch_at(&self.client, at)
                    .await
                    .ok_or(AtError::NotFound)?
                    .inspect_err(
                        |error| warn!(instance = id.0, %error, "fetch for another time failed"),
                    )?;
                self.fetched_at
                    .lock()
                    .expect("no panics while locked")
                    .insert(key, (Instant::now(), data.clone()));
                data
            }
        };
        let ctx = ViewContext {
            locale: target.locale,
            now,
        };
        target.instance.view(&data, &ctx).map_err(|error| {
            warn!(instance = id.0, error, "fetched data does not fit the view");
            AtError::Fetch(FetchError::InvalidData(error))
        })
    }
}

/// Runs one fetch task per enabled pane instance and keeps the display
/// snapshot up to date. Dropping it stops all tasks.
#[derive(Debug)]
pub struct Runtime {
    feed: DisplayFeed,
    task: JoinHandle<()>,
}

impl Runtime {
    pub fn start(
        config: watch::Receiver<Arc<Config>>,
        secrets: watch::Receiver<Arc<Secrets>>,
        client: Arc<HttpClient>,
        options: Options,
    ) -> std::io::Result<Self> {
        create_private_dir(&options.cache_dir)?;
        let (updates_tx, updates) = mpsc::unbounded_channel();
        let (refresh, refreshes) = mpsc::unbounded_channel();
        let (ranges, range_queries) = mpsc::unbounded_channel();
        let (targets, target_queries) = mpsc::unbounded_channel();
        let (events, _) = broadcast::channel(EVENT_BUFFER);
        let mut actor = Actor {
            config,
            secrets,
            client: client.clone(),
            options,
            tasks: HashMap::new(),
            states: HashMap::new(),
            updates_tx,
            next_generation: 0,
            snapshot: watch::Sender::new(Arc::new(Snapshot::new(
                DisplaySettings {
                    language: Default::default(),
                    blank_timeout_seconds: 0,
                },
                Vec::new(),
            ))),
            events: events.clone(),
        };
        actor.reconcile();
        actor
            .snapshot
            .send_replace(Arc::new(actor.render(Timestamp::now())));
        let feed = DisplayFeed {
            snapshot: actor.snapshot.subscribe(),
            events,
            refresh,
            ranges,
            targets,
            client,
            fetched_at: Arc::default(),
        };
        let task = tokio::spawn(actor.run(updates, refreshes, range_queries, target_queries));
        Ok(Self { feed, task })
    }

    pub fn feed(&self) -> DisplayFeed {
        self.feed.clone()
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Fetched {
    fetched_at: Timestamp,
    data: serde_json::Value,
}

#[derive(Debug, Clone, Default)]
struct PaneState {
    fetched: Option<Fetched>,
    error: Option<FetchError>,
    fetching: bool,
}

/// a restart is needed when any of these change
#[derive(PartialEq)]
struct TaskKey {
    pane_type: String,
    settings: toml::Table,
    secrets: Option<toml::Table>,
}

struct Running {
    key: TaskKey,
    generation: u64,
    instance: Arc<dyn Instance>,
    refresh: Arc<Notify>,
    handle: JoinHandle<()>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

struct Update {
    id: InstanceId,
    generation: u64,
    state: PaneState,
}

struct Actor {
    config: watch::Receiver<Arc<Config>>,
    secrets: watch::Receiver<Arc<Secrets>>,
    client: Arc<HttpClient>,
    options: Options,
    tasks: HashMap<InstanceId, Running>,
    states: HashMap<InstanceId, PaneState>,
    updates_tx: mpsc::UnboundedSender<Update>,
    // updates from an aborted task can still be queued; the generation tells them apart
    next_generation: u64,
    snapshot: watch::Sender<Arc<Snapshot>>,
    events: broadcast::Sender<DisplayEvent>,
}

impl Actor {
    async fn run(
        mut self,
        mut updates: mpsc::UnboundedReceiver<Update>,
        mut refreshes: mpsc::UnboundedReceiver<InstanceId>,
        mut ranges: mpsc::UnboundedReceiver<RangeQuery>,
        mut targets: mpsc::UnboundedReceiver<TargetQuery>,
    ) {
        loop {
            tokio::select! {
                changed = self.config.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    self.reconcile();
                }
                changed = self.secrets.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    self.reconcile();
                }
                Some(update) = updates.recv() => {
                    if self.tasks.get(&update.id).is_some_and(|r| r.generation == update.generation) {
                        self.states.insert(update.id, update.state);
                    }
                }
                Some(id) = refreshes.recv() => {
                    if let Some(running) = self.tasks.get(&id) {
                        // only a waiting task hears it, one that is fetching right now ignores it
                        running.refresh.notify_waiters();
                    }
                    continue;
                }
                Some(query) = ranges.recv() => {
                    let _ = query.reply.send(self.range(&query.id, query.from, query.to));
                    continue;
                }
                Some(query) = targets.recv() => {
                    let target = self.tasks.get(&query.id).map(|running| Target {
                        generation: running.generation,
                        instance: running.instance.clone(),
                        locale: self.context(Timestamp::now()).locale,
                    });
                    let _ = query.reply.send(target);
                    continue;
                }
                () = sleep(until_next_minute(Timestamp::now())) => {}
            }
            self.publish(Timestamp::now());
        }
    }

    fn enabled_panes(config: &Config) -> impl Iterator<Item = &PaneInstance> {
        config
            .pages
            .iter()
            .filter(|p| p.enabled)
            .flat_map(|p| &p.panes)
            .filter(|p| p.enabled)
    }

    /// starts, stops and restarts tasks to match config and secrets
    fn reconcile(&mut self) {
        let config = self.config.borrow_and_update().clone();
        let secrets = self.secrets.borrow_and_update().clone();
        let mut wanted = HashMap::new();
        for pane in Self::enabled_panes(&config) {
            let key = TaskKey {
                pane_type: pane.pane_type.clone(),
                settings: pane.settings.clone(),
                secrets: secrets.0.get(&pane.id).cloned(),
            };
            wanted.insert(pane.id.clone(), key);
        }

        self.tasks
            .retain(|id, running| wanted.get(id) == Some(&running.key));
        self.states.retain(|id, _| self.tasks.contains_key(id));

        for (id, key) in wanted {
            if self.tasks.contains_key(&id) {
                continue;
            }
            let Some(pane_type) = pane::find(&key.pane_type) else {
                warn!(
                    instance = id.0,
                    pane_type = key.pane_type,
                    "unknown pane type"
                );
                continue;
            };
            let empty = toml::Table::new();
            let instance =
                match pane_type.instance(&key.settings, key.secrets.as_ref().unwrap_or(&empty)) {
                    Ok(instance) => instance,
                    Err(error) => {
                        warn!(instance = id.0, error, "invalid pane settings or secrets");
                        continue;
                    }
                };
            info!(instance = id.0, pane_type = key.pane_type, "starting pane");
            let generation = self.next_generation;
            self.next_generation += 1;
            let cache = Cache {
                path: self.options.cache_dir.join(format!("{}.json", id.0)),
                pane_type: key.pane_type.clone(),
                settings: key.settings.clone(),
            };
            let refresh = Arc::new(Notify::new());
            let handle = tokio::spawn(fetch_loop(
                id.clone(),
                generation,
                instance.clone(),
                self.client.clone(),
                cache,
                self.updates_tx.clone(),
                self.options.clone(),
                refresh.clone(),
            ));
            self.tasks.insert(
                id,
                Running {
                    key,
                    generation,
                    instance,
                    refresh,
                    handle,
                },
            );
        }
    }

    fn context(&self, now: Timestamp) -> ViewContext {
        let config = self.config.borrow();
        let time_zone = TimeZone::get(&config.general.time_zone).unwrap_or(TimeZone::UTC);
        ViewContext {
            locale: Locale::new(config.general.language, time_zone),
            now,
        }
    }

    fn range(&self, id: &InstanceId, from: Date, to: Date) -> Option<Layout> {
        let running = self.tasks.get(id)?;
        let fetched = self.states.get(id)?.fetched.as_ref()?;
        let ctx = self.context(Timestamp::now());
        running
            .instance
            .view_range(&fetched.data, &ctx, from, to)
            .inspect_err(|error| warn!(instance = id.0, error, "cached data does not fit the view"))
            .ok()
            .flatten()
    }

    fn render(&self, now: Timestamp) -> Snapshot {
        let config = self.config.borrow().clone();
        let ctx = self.context(now);
        let pages = config
            .pages
            .iter()
            .filter(|page| page.enabled)
            .map(|page| Page {
                id: page.id.clone(),
                title: page.title.clone(),
                panes: page
                    .panes
                    .iter()
                    .filter(|p| p.enabled)
                    .map(|p| self.view(p, &ctx))
                    .collect(),
            })
            .collect();
        let settings = DisplaySettings {
            language: config.general.language,
            blank_timeout_seconds: config.general.blank_timeout_seconds,
        };
        Snapshot::new(settings, pages)
    }

    fn view(&self, pane: &PaneInstance, ctx: &ViewContext) -> PaneView {
        let locale = &ctx.locale;
        let title = pane.title.clone().unwrap_or_else(|| {
            pane::find(&pane.pane_type)
                .map_or(pane.pane_type.clone(), |t| locale.text(t.name(), None))
        });
        let state = self.states.get(&pane.id).cloned().unwrap_or_default();
        let running = self.tasks.get(&pane.id);
        let mut error_text = state.error.as_ref().map(|e| e.text(locale));

        let layout = match (&state.fetched, running) {
            (Some(fetched), Some(running)) => running
                .instance
                .view(&fetched.data, ctx)
                .unwrap_or_else(|error| {
                    warn!(
                        instance = pane.id.0,
                        error, "cached or fetched data does not fit the view"
                    );
                    error_text = Some(FetchError::InvalidData(error).text(locale));
                    empty_layout()
                }),
            (None, Some(_)) if state.error.is_none() => Layout::Text {
                lines: vec![TextLine {
                    text: locale.text("status-loading", None),
                    detail: None,
                }],
            },
            _ => empty_layout(),
        };

        let schedule = running.map(|r| r.instance.schedule());
        let stale_after = schedule.and_then(|s| s.stale_after);
        // data fetched once, like the clock's, has no age worth showing
        let refreshes = schedule.is_some_and(|s| s.refresh.is_some());
        let stale = state.fetched.as_ref().is_some_and(|fetched| {
            state.error.is_some()
                || stale_after.is_some_and(|limit| {
                    ctx.now.duration_since(fetched.fetched_at).unsigned_abs() > limit
                })
        });
        let updated_at_text = state.fetched.as_ref().filter(|_| refreshes).map(|fetched| {
            locale.text_with(
                "status-updated",
                "time",
                locale.moment(fetched.fetched_at, ctx.now),
            )
        });

        PaneView {
            instance_id: pane.id.clone(),
            title,
            status: PaneStatus {
                updated_at_text,
                stale,
                error_text,
                refreshable: refreshes,
                refreshing: state.fetching && refreshes,
            },
            layout,
        }
    }

    /// re-renders everything and sends the smallest events that bring a client up to date
    fn publish(&self, now: Timestamp) {
        let new = self.render(now);
        let old = self.snapshot.borrow().clone();
        if *old == new {
            return;
        }
        // send errors only mean that no client is connected
        if structure_changed(&old, &new) || old.settings.language != new.settings.language {
            let _ = self.events.send(DisplayEvent::LayoutChanged(new.clone()));
        } else {
            if old.settings != new.settings {
                let _ = self
                    .events
                    .send(DisplayEvent::SettingsChanged(new.settings.clone()));
            }
            let old_panes = old.pages.iter().flat_map(|p| &p.panes);
            let new_panes = new.pages.iter().flat_map(|p| &p.panes);
            for (old_pane, new_pane) in old_panes.zip(new_panes) {
                if old_pane != new_pane {
                    let _ = self
                        .events
                        .send(DisplayEvent::PaneUpdated(new_pane.clone()));
                }
            }
        }
        self.snapshot.send_replace(Arc::new(new));
    }
}

fn empty_layout() -> Layout {
    Layout::Text { lines: Vec::new() }
}

/// pages, their titles, and which panes are where
fn structure_changed(old: &Snapshot, new: &Snapshot) -> bool {
    old.pages.len() != new.pages.len()
        || old.pages.iter().zip(&new.pages).any(|(a, b)| {
            a.id != b.id
                || a.title != b.title
                || a.panes.len() != b.panes.len()
                || a.panes
                    .iter()
                    .zip(&b.panes)
                    .any(|(x, y)| x.instance_id != y.instance_id)
        })
}

/// re-rendering on the minute keeps the clock and relative times exact
pub fn until_next_minute(now: Timestamp) -> Duration {
    let into_minute = now.as_millisecond().rem_euclid(60_000);
    Duration::from_millis(u64::try_from(60_000 - into_minute).unwrap_or(60_000))
}

/// the last successful fetch, valid only for the pane type and settings it was fetched with
struct Cache {
    path: PathBuf,
    pane_type: String,
    settings: toml::Table,
}

#[derive(Serialize, Deserialize)]
struct CacheFile {
    pane_type: String,
    settings: toml::Table,
    #[serde(flatten)]
    fetched: Fetched,
}

impl Cache {
    fn load(&self) -> Option<Fetched> {
        let text = fs::read_to_string(&self.path).ok()?;
        let file: CacheFile = serde_json::from_str(&text).ok()?;
        (file.pane_type == self.pane_type && file.settings == self.settings).then_some(file.fetched)
    }

    fn store(&self, fetched: &Fetched) {
        let file = CacheFile {
            pane_type: self.pane_type.clone(),
            settings: self.settings.clone(),
            fetched: fetched.clone(),
        };
        let result = serde_json::to_vec(&file)
            .map_err(std::io::Error::other)
            .and_then(|json| write_atomic(&self.path, &json, CACHE_MODE));
        if let Err(error) = result {
            warn!(path = %self.path.display(), %error, "cannot write pane cache");
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn fetch_loop(
    id: InstanceId,
    generation: u64,
    instance: Arc<dyn Instance>,
    client: Arc<HttpClient>,
    cache: Cache,
    updates: mpsc::UnboundedSender<Update>,
    options: Options,
    refresh: Arc<Notify>,
) {
    let send = |state: &PaneState| {
        let _ = updates.send(Update {
            id: id.clone(),
            generation,
            state: state.clone(),
        });
    };
    let mut state = PaneState {
        fetched: cache.load(),
        error: None,
        fetching: true,
    };
    send(&state);

    let schedule = instance.schedule();
    let mut backoff = options.min_backoff;
    loop {
        if !state.fetching {
            state.fetching = true;
            send(&state);
        }
        let started = Instant::now();
        let result = instance.fetch(&client).await;
        // listening before the state goes out, so a refresh asked for right after is not missed
        let refreshed = refresh.notified();
        tokio::pin!(refreshed);
        refreshed.as_mut().enable();
        let wait = match result {
            Ok(data) => {
                let fetched = Fetched {
                    fetched_at: Timestamp::now(),
                    data,
                };
                cache.store(&fetched);
                state = PaneState {
                    fetched: Some(fetched),
                    error: None,
                    fetching: false,
                };
                send(&state);
                backoff = options.min_backoff;
                match schedule.refresh {
                    Some(interval) => interval,
                    None => return,
                }
            }
            Err(error) => {
                warn!(instance = id.0, %error, "fetch failed");
                state.error = Some(error);
                state.fetching = false;
                send(&state);
                let wait = schedule
                    .refresh
                    .map_or(backoff, |interval| backoff.min(interval));
                backoff = (backoff * 2).min(options.max_backoff);
                wait
            }
        };
        tokio::select! {
            () = sleep(wait) => {}
            () = refreshed => sleep_until(started + options.min_refresh_interval).await,
        }
    }
}
