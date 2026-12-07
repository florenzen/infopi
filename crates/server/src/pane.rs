// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use infokiosk_protocol::Layout;
use infokiosk_protocol::admin::SearchResult;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::http::HttpClient;
use crate::locale::{Locale, Message};
use crate::panes;

pub struct ViewContext {
    pub locale: Locale,
    pub now: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    /// http or https
    Url,
    Integer {
        min: i64,
        max: i64,
    },
    Select(&'static [&'static str]),
    /// a list of strings
    List,
    /// stored in `secrets.toml`, never sent back to the browser
    Secret,
    /// an array of tables with these fields, none of them secret
    Records(&'static [Field]),
    /// a table with `id` and `name`, picked from what [`PaneType::search`] finds
    Search,
}

/// one settings or secrets field, as the admin form shows it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    pub key: &'static str,
    /// i18n key
    pub label: &'static str,
    pub kind: FieldKind,
    pub required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    /// `None` fetches once
    pub refresh: Option<Duration>,
    /// `None` never goes stale by age, only through a failed fetch
    pub stale_after: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    #[error("network: {0}")]
    Network(String),
    #[error("HTTP status {0}")]
    Status(u16),
    #[error("invalid data: {0}")]
    InvalidData(String),
    #[error("missing secret {0}")]
    MissingSecret(&'static str),
    /// a refused login, or no permission for the data
    #[error("refused: {0}")]
    Refused(String),
}

impl FetchError {
    /// for the display; the details go to the log
    pub fn text(&self, locale: &Locale) -> String {
        match self {
            Self::Network(_) => locale.text("error-network", None),
            Self::Status(status) => locale.text_with("error-http-status", "status", *status),
            Self::InvalidData(_) => locale.text("error-invalid-data", None),
            Self::MissingSecret(_) => locale.text("error-missing-secret", None),
            Self::Refused(_) => locale.text("error-refused", None),
        }
    }
}

impl From<reqwest::Error> for FetchError {
    fn from(error: reqwest::Error) -> Self {
        match error.status() {
            Some(status) => Self::Status(status.as_u16()),
            None if error.is_decode() => Self::InvalidData(error.to_string()),
            None => Self::Network(error.to_string()),
        }
    }
}

/// for pane types without settings or secrets
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nothing {}

pub trait PaneType: Send + Sync + 'static {
    const ID: &'static str;
    /// i18n key
    const NAME: &'static str;
    /// settings and secrets fields, in form order
    const FIELDS: &'static [Field];

    type Settings: DeserializeOwned + Send + Sync;
    type Secrets: DeserializeOwned + Default + Send + Sync;
    /// cached as JSON, so it survives restarts
    type Data: Serialize + DeserializeOwned + Send + Sync;

    /// checks across fields; single fields are checked against [`Self::FIELDS`] already
    fn validate(_settings: &Self::Settings) -> Vec<(String, Message)> {
        Vec::new()
    }

    fn schedule(settings: &Self::Settings) -> Schedule;

    fn fetch(
        settings: &Self::Settings,
        secrets: &Self::Secrets,
        client: &HttpClient,
    ) -> impl Future<Output = Result<Self::Data, FetchError>> + Send;

    fn view(settings: &Self::Settings, data: &Self::Data, ctx: &ViewContext) -> Layout;

    /// The data from `at` on instead of from now, fetched when the display asks for it;
    /// [`Self::view`] shows it. `None` for pane types that only show the present.
    fn fetch_at(
        _settings: &Self::Settings,
        _secrets: &Self::Secrets,
        _client: &HttpClient,
        _at: Timestamp,
    ) -> impl Future<Output = Option<Result<Self::Data, FetchError>>> + Send {
        std::future::ready(None)
    }

    /// what a [`FieldKind::Search`] field offers for `query`
    fn search(
        _field: &str,
        _query: &str,
        _client: &HttpClient,
    ) -> impl Future<Output = Result<Vec<SearchResult>, FetchError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }

    /// the layout for the days `from` until before `to`, for panes the display pages
    /// through beyond what [`Self::view`] holds
    fn view_range(
        _settings: &Self::Settings,
        _data: &Self::Data,
        _ctx: &ViewContext,
        _from: Date,
        _to: Date,
    ) -> Option<Layout> {
        None
    }
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// [`PaneType`] with settings as TOML tables and data as JSON, for the runtime and the registry
pub trait DynPaneType: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn fields(&self) -> &'static [Field];
    /// `(field, message)` pairs
    fn validate_settings(&self, settings: &toml::Table) -> Vec<(String, Message)>;
    fn validate_secrets(&self, secrets: &toml::Table) -> Vec<(String, Message)>;
    fn instance(
        &self,
        settings: &toml::Table,
        secrets: &toml::Table,
    ) -> Result<Arc<dyn Instance>, String>;
    fn search<'a>(
        &self,
        field: &'a str,
        query: &'a str,
        client: &'a HttpClient,
    ) -> BoxFuture<'a, Result<Vec<SearchResult>, FetchError>>;
}

/// a pane instance with parsed settings and secrets
pub trait Instance: Send + Sync {
    fn schedule(&self) -> Schedule;
    fn fetch<'a>(
        &'a self,
        client: &'a HttpClient,
    ) -> BoxFuture<'a, Result<serde_json::Value, FetchError>>;
    fn view(&self, data: &serde_json::Value, ctx: &ViewContext) -> Result<Layout, String>;
    fn view_range(
        &self,
        data: &serde_json::Value,
        ctx: &ViewContext,
        from: Date,
        to: Date,
    ) -> Result<Option<Layout>, String>;
    /// `None` when the pane type only shows the present
    fn fetch_at<'a>(
        &'a self,
        client: &'a HttpClient,
        at: Timestamp,
    ) -> BoxFuture<'a, Option<Result<serde_json::Value, FetchError>>>;
}

pub struct Erased<T>(PhantomData<fn() -> T>);

impl<T> Erased<T> {
    pub const NEW: Self = Self(PhantomData);
}

impl<T: PaneType> DynPaneType for Erased<T> {
    fn id(&self) -> &'static str {
        T::ID
    }

    fn name(&self) -> &'static str {
        T::NAME
    }

    fn fields(&self) -> &'static [Field] {
        T::FIELDS
    }

    fn validate_settings(&self, settings: &toml::Table) -> Vec<(String, Message)> {
        let mut errors = check_fields(T::FIELDS, settings, false);
        if errors.is_empty() {
            match parse::<T::Settings>(settings) {
                Ok(parsed) => errors.extend(T::validate(&parsed)),
                Err(details) => errors.push((String::new(), invalid(details))),
            }
        }
        errors
    }

    fn validate_secrets(&self, secrets: &toml::Table) -> Vec<(String, Message)> {
        let mut errors = check_fields(T::FIELDS, secrets, true);
        if errors.is_empty()
            && let Err(details) = parse::<T::Secrets>(secrets)
        {
            errors.push((String::new(), invalid(details)));
        }
        errors
    }

    fn instance(
        &self,
        settings: &toml::Table,
        secrets: &toml::Table,
    ) -> Result<Arc<dyn Instance>, String> {
        let missing_secret = T::FIELDS
            .iter()
            .find(|f| f.kind == FieldKind::Secret && f.required && !secrets.contains_key(f.key))
            .map(|f| f.key);
        Ok(Arc::new(Typed::<T> {
            settings: parse(settings)?,
            secrets: parse(secrets)?,
            missing_secret,
        }))
    }

    fn search<'a>(
        &self,
        field: &'a str,
        query: &'a str,
        client: &'a HttpClient,
    ) -> BoxFuture<'a, Result<Vec<SearchResult>, FetchError>> {
        Box::pin(T::search(field, query, client))
    }
}

struct Typed<T: PaneType> {
    settings: T::Settings,
    secrets: T::Secrets,
    missing_secret: Option<&'static str>,
}

impl<T: PaneType> Instance for Typed<T> {
    fn schedule(&self) -> Schedule {
        T::schedule(&self.settings)
    }

    fn fetch<'a>(
        &'a self,
        client: &'a HttpClient,
    ) -> BoxFuture<'a, Result<serde_json::Value, FetchError>> {
        Box::pin(async move {
            if let Some(key) = self.missing_secret {
                return Err(FetchError::MissingSecret(key));
            }
            let data = T::fetch(&self.settings, &self.secrets, client).await?;
            serde_json::to_value(data).map_err(|e| FetchError::InvalidData(e.to_string()))
        })
    }

    fn view(&self, data: &serde_json::Value, ctx: &ViewContext) -> Result<Layout, String> {
        let data = T::Data::deserialize(data).map_err(|e| e.to_string())?;
        Ok(T::view(&self.settings, &data, ctx))
    }

    fn view_range(
        &self,
        data: &serde_json::Value,
        ctx: &ViewContext,
        from: Date,
        to: Date,
    ) -> Result<Option<Layout>, String> {
        let data = T::Data::deserialize(data).map_err(|e| e.to_string())?;
        Ok(T::view_range(&self.settings, &data, ctx, from, to))
    }

    fn fetch_at<'a>(
        &'a self,
        client: &'a HttpClient,
        at: Timestamp,
    ) -> BoxFuture<'a, Option<Result<serde_json::Value, FetchError>>> {
        Box::pin(async move {
            if let Some(key) = self.missing_secret {
                return Some(Err(FetchError::MissingSecret(key)));
            }
            let data = T::fetch_at(&self.settings, &self.secrets, client, at).await?;
            Some(data.and_then(|data| {
                serde_json::to_value(data).map_err(|e| FetchError::InvalidData(e.to_string()))
            }))
        })
    }
}

fn parse<T: DeserializeOwned>(table: &toml::Table) -> Result<T, String> {
    toml::Value::Table(table.clone())
        .try_into()
        .map_err(|e: toml::de::Error| e.message().to_owned())
}

/// the type's own check failed, with details only a developer understands
fn invalid(details: String) -> Message {
    Message::new("config-invalid").with("details", details)
}

/// `secrets` selects which half of the fields the table holds
fn check_fields(fields: &[Field], table: &toml::Table, secrets: bool) -> Vec<(String, Message)> {
    let mut errors = Vec::new();
    for key in table.keys() {
        match fields.iter().find(|f| f.key == key) {
            None => errors.push((key.clone(), Message::new("config-unknown-setting"))),
            Some(f) if (f.kind == FieldKind::Secret) != secrets => {
                let key_name = if secrets {
                    "config-not-a-secret"
                } else {
                    "config-a-secret"
                };
                errors.push((key.clone(), Message::new(key_name)));
            }
            Some(_) => {}
        }
    }
    for field in fields
        .iter()
        .filter(|f| (f.kind == FieldKind::Secret) == secrets)
    {
        match table.get(field.key) {
            None if field.required && !secrets => {
                errors.push((field.key.to_owned(), Message::new("config-required")));
            }
            None => {}
            Some(value) => match field.kind {
                FieldKind::Records(fields) => {
                    errors.extend(check_records(field, fields, value));
                }
                kind => {
                    if let Err(message) = check_value(kind, value) {
                        errors.push((field.key.to_owned(), message));
                    }
                }
            },
        }
    }
    errors
}

fn check_records(field: &Field, fields: &[Field], value: &toml::Value) -> Vec<(String, Message)> {
    let items = match value.as_array() {
        Some(items) if items.iter().all(toml::Value::is_table) => items,
        _ => return vec![(field.key.to_owned(), Message::new("config-not-records"))],
    };
    if field.required && items.is_empty() {
        return vec![(field.key.to_owned(), Message::new("config-required"))];
    }
    items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| Some((i, item.as_table()?)))
        .flat_map(|(i, table)| {
            check_fields(fields, table, false)
                .into_iter()
                .map(move |(key, message)| (format!("{}.{i}.{key}", field.key), message))
        })
        .collect()
}

fn check_value(kind: FieldKind, value: &toml::Value) -> Result<(), Message> {
    match kind {
        FieldKind::Text | FieldKind::Secret => match value.as_str() {
            Some(text) if !text.trim().is_empty() => Ok(()),
            Some(_) => Err(Message::new("config-empty")),
            None => Err(Message::new("config-not-text")),
        },
        FieldKind::Url => {
            let text = value.as_str().ok_or(Message::new("config-not-text"))?;
            match reqwest::Url::parse(text) {
                Ok(url) if matches!(url.scheme(), "http" | "https") => Ok(()),
                _ => Err(Message::new("config-invalid-url")),
            }
        }
        FieldKind::Integer { min, max } => match value.as_integer() {
            Some(n) if (min..=max).contains(&n) => Ok(()),
            _ => Err(Message::new("config-integer-range")
                .with("min", min)
                .with("max", max)),
        },
        FieldKind::Select(options) => match value.as_str() {
            Some(choice) if options.contains(&choice) => Ok(()),
            _ => Err(Message::new("config-select").with("options", options.join(", "))),
        },
        FieldKind::List => match value.as_array() {
            Some(items) if items.iter().all(toml::Value::is_str) => Ok(()),
            _ => Err(Message::new("config-not-list")),
        },
        FieldKind::Search => {
            let filled = |key: &str| {
                value
                    .get(key)
                    .and_then(toml::Value::as_str)
                    .is_some_and(|text| !text.trim().is_empty())
            };
            match value.as_table() {
                Some(table) if table.len() == 2 && filled("id") && filled("name") => Ok(()),
                _ => Err(Message::new("config-not-picked")),
            }
        }
        FieldKind::Records(_) => unreachable!("checked by check_records"),
    }
}

/// adding a pane type: a module in `panes` and one line here
pub static PANE_TYPES: &[&dyn DynPaneType] = &[
    &Erased::<panes::calendar::Calendar>::NEW,
    &Erased::<panes::clock::Clock>::NEW,
    &Erased::<panes::demo_http::DemoHttp>::NEW,
    &Erased::<panes::departures::Departures>::NEW,
    &Erased::<panes::dsbmobile::DsbMobile>::NEW,
    &Erased::<panes::weather::Weather>::NEW,
    &Erased::<panes::webuntis::WebUntis>::NEW,
];

pub fn find(id: &str) -> Option<&'static dyn DynPaneType> {
    PANE_TYPES.iter().copied().find(|t| t.id() == id)
}
