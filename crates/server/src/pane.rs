use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use infokiosk_protocol::Layout;
use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::http::HttpClient;
use crate::locale::Locale;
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
}

impl FetchError {
    /// for the display; the details go to the log
    pub fn text(&self, locale: &Locale) -> String {
        match self {
            Self::Network(_) => locale.text("error-network", None),
            Self::Status(status) => locale.text_with("error-http-status", "status", *status),
            Self::InvalidData(_) => locale.text("error-invalid-data", None),
            Self::MissingSecret(_) => locale.text("error-missing-secret", None),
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
    fn validate(_settings: &Self::Settings) -> Vec<(String, String)> {
        Vec::new()
    }

    fn schedule(settings: &Self::Settings) -> Schedule;

    fn fetch(
        settings: &Self::Settings,
        secrets: &Self::Secrets,
        client: &HttpClient,
    ) -> impl Future<Output = Result<Self::Data, FetchError>> + Send;

    fn view(settings: &Self::Settings, data: &Self::Data, ctx: &ViewContext) -> Layout;
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// [`PaneType`] with settings as TOML tables and data as JSON, for the runtime and the registry
pub trait DynPaneType: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn fields(&self) -> &'static [Field];
    /// `(field, message)` pairs
    fn validate_settings(&self, settings: &toml::Table) -> Vec<(String, String)>;
    fn validate_secrets(&self, secrets: &toml::Table) -> Vec<(String, String)>;
    fn instance(
        &self,
        settings: &toml::Table,
        secrets: &toml::Table,
    ) -> Result<Arc<dyn Instance>, String>;
}

/// a pane instance with parsed settings and secrets
pub trait Instance: Send + Sync {
    fn schedule(&self) -> Schedule;
    fn fetch<'a>(
        &'a self,
        client: &'a HttpClient,
    ) -> BoxFuture<'a, Result<serde_json::Value, FetchError>>;
    fn view(&self, data: &serde_json::Value, ctx: &ViewContext) -> Result<Layout, String>;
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

    fn validate_settings(&self, settings: &toml::Table) -> Vec<(String, String)> {
        let mut errors = check_fields(T::FIELDS, settings, false);
        if errors.is_empty() {
            match parse::<T::Settings>(settings) {
                Ok(parsed) => errors.extend(T::validate(&parsed)),
                Err(message) => errors.push((String::new(), message)),
            }
        }
        errors
    }

    fn validate_secrets(&self, secrets: &toml::Table) -> Vec<(String, String)> {
        let mut errors = check_fields(T::FIELDS, secrets, true);
        if errors.is_empty()
            && let Err(message) = parse::<T::Secrets>(secrets)
        {
            errors.push((String::new(), message));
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
}

fn parse<T: DeserializeOwned>(table: &toml::Table) -> Result<T, String> {
    toml::Value::Table(table.clone())
        .try_into()
        .map_err(|e: toml::de::Error| e.message().to_owned())
}

/// `secrets` selects which half of the fields the table holds
fn check_fields(fields: &[Field], table: &toml::Table, secrets: bool) -> Vec<(String, String)> {
    let mut errors = Vec::new();
    for key in table.keys() {
        match fields.iter().find(|f| f.key == key) {
            None => errors.push((key.clone(), "unknown setting".to_owned())),
            Some(f) if (f.kind == FieldKind::Secret) != secrets => {
                let message = if secrets {
                    "not a secret, belongs in config.toml"
                } else {
                    "a secret, belongs in secrets.toml"
                };
                errors.push((key.clone(), message.to_owned()));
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
                errors.push((field.key.to_owned(), "required".to_owned()));
            }
            None => {}
            Some(value) => {
                if let Err(message) = check_value(field.kind, value) {
                    errors.push((field.key.to_owned(), message));
                }
            }
        }
    }
    errors
}

fn check_value(kind: FieldKind, value: &toml::Value) -> Result<(), String> {
    match kind {
        FieldKind::Text | FieldKind::Secret => match value.as_str() {
            Some(text) if !text.trim().is_empty() => Ok(()),
            Some(_) => Err("must not be empty".to_owned()),
            None => Err("must be a string".to_owned()),
        },
        FieldKind::Url => {
            let text = value.as_str().ok_or("must be a string")?;
            let url = reqwest::Url::parse(text).map_err(|e| format!("invalid URL: {e}"))?;
            if matches!(url.scheme(), "http" | "https") {
                Ok(())
            } else {
                Err("must be an http or https URL".to_owned())
            }
        }
        FieldKind::Integer { min, max } => match value.as_integer() {
            Some(n) if (min..=max).contains(&n) => Ok(()),
            _ => Err(format!("must be a whole number between {min} and {max}")),
        },
        FieldKind::Select(options) => match value.as_str() {
            Some(choice) if options.contains(&choice) => Ok(()),
            _ => Err(format!("must be one of {}", options.join(", "))),
        },
        FieldKind::List => match value.as_array() {
            Some(items) if items.iter().all(toml::Value::is_str) => Ok(()),
            _ => Err("must be a list of strings".to_owned()),
        },
    }
}

/// adding a pane type: a module in `panes` and one line here
pub static PANE_TYPES: &[&dyn DynPaneType] = &[
    &Erased::<panes::clock::Clock>::NEW,
    &Erased::<panes::demo_http::DemoHttp>::NEW,
];

pub fn find(id: &str) -> Option<&'static dyn DynPaneType> {
    PANE_TYPES.iter().copied().find(|t| t.id() == id)
}
