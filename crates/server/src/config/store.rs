// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::watch;
use toml_edit::DocumentMut;

use super::fs::{create_private_dir, write_atomic};
use super::migrate::{CURRENT_VERSION, migrate, version_of};
use super::model::{Config, Secrets, Users, ValidationErrors};

pub const CONFIG_FILE: &str = "config.toml";
pub const SECRETS_FILE: &str = "secrets.toml";
pub const USERS_FILE: &str = "users.toml";
pub const BACKUP_DIR: &str = "backup";

const CONFIG_MODE: u32 = 0o644;
const PRIVATE_MODE: u32 = 0o600;
const DEFAULT_CONFIG: &str = include_str!("default_config.toml");

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{path}: {message}")]
    Parse { path: PathBuf, message: String },
    #[error("{path}: {errors}")]
    Invalid {
        path: PathBuf,
        errors: ValidationErrors,
    },
    #[error("{path}: version {found} is newer than this server supports ({CURRENT_VERSION})")]
    TooNew { path: PathBuf, found: u32 },
    #[error("{path}: migration {message}")]
    Migration { path: PathBuf, message: String },
}

impl ConfigError {
    fn io(path: &Path) -> impl FnOnce(io::Error) -> Self {
        let path = path.to_owned();
        move |source| Self::Io { path, source }
    }
}

/// owns `config.toml` and publishes every accepted change to subscribers
#[derive(Debug)]
pub struct ConfigStore {
    path: PathBuf,
    document: DocumentMut,
    sender: watch::Sender<Arc<Config>>,
}

impl ConfigStore {
    /// writes the default config on first start, migrates an older one after backing it up
    pub fn open(data_dir: &Path) -> Result<Self, ConfigError> {
        let path = data_dir.join(CONFIG_FILE);
        if !path.exists() {
            write_atomic(&path, DEFAULT_CONFIG.as_bytes(), CONFIG_MODE)
                .map_err(ConfigError::io(&path))?;
        }
        let text = fs::read_to_string(&path).map_err(ConfigError::io(&path))?;
        let mut document = parse_document(&path, &text)?;

        let version = version_of(&document).map_err(|message| ConfigError::Parse {
            path: path.clone(),
            message,
        })?;
        if version > CURRENT_VERSION {
            return Err(ConfigError::TooNew {
                path,
                found: version,
            });
        }
        if version < CURRENT_VERSION {
            backup(data_dir, &path, version)?;
            migrate(&mut document, version).map_err(|message| ConfigError::Migration {
                path: path.clone(),
                message,
            })?;
            let config = typed(&path, &document)?;
            write_atomic(&path, document.to_string().as_bytes(), CONFIG_MODE)
                .map_err(ConfigError::io(&path))?;
            let (sender, _) = watch::channel(Arc::new(config));
            return Ok(Self {
                path,
                document,
                sender,
            });
        }

        let config = typed(&path, &document)?;
        let (sender, _) = watch::channel(Arc::new(config));
        Ok(Self {
            path,
            document,
            sender,
        })
    }

    pub fn current(&self) -> Arc<Config> {
        self.sender.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<Config>> {
        self.sender.subscribe()
    }

    /// Applies `edit` to a copy of the TOML document. Only if the result parses
    /// and validates is it written and published; otherwise nothing changes.
    pub fn update(
        &mut self,
        edit: impl FnOnce(&mut DocumentMut),
    ) -> Result<Arc<Config>, ConfigError> {
        let mut document = self.document.clone();
        edit(&mut document);
        let config = Arc::new(typed(&self.path, &document)?);
        write_atomic(&self.path, document.to_string().as_bytes(), CONFIG_MODE)
            .map_err(ConfigError::io(&self.path))?;
        self.document = document;
        self.sender.send_replace(config.clone());
        Ok(config)
    }
}

fn parse_document(path: &Path, text: &str) -> Result<DocumentMut, ConfigError> {
    text.parse::<DocumentMut>().map_err(|e| ConfigError::Parse {
        path: path.to_owned(),
        message: e.to_string(),
    })
}

fn typed(path: &Path, document: &DocumentMut) -> Result<Config, ConfigError> {
    let config: Config = toml::from_str(&document.to_string()).map_err(|e| ConfigError::Parse {
        path: path.to_owned(),
        message: e.to_string(),
    })?;
    config.validate().map_err(|errors| ConfigError::Invalid {
        path: path.to_owned(),
        errors,
    })?;
    Ok(config)
}

fn backup(data_dir: &Path, path: &Path, version: u32) -> Result<(), ConfigError> {
    let dir = data_dir.join(BACKUP_DIR);
    create_private_dir(&dir).map_err(ConfigError::io(&dir))?;
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let target = dir.join(format!("config.v{version}.{seconds}.toml"));
    fs::copy(path, &target).map_err(ConfigError::io(&target))?;
    Ok(())
}

pub fn load_secrets(data_dir: &Path) -> Result<Secrets, ConfigError> {
    let path = data_dir.join(SECRETS_FILE);
    let secrets: Secrets = load_private(&path)?;
    secrets
        .validate()
        .map_err(|errors| ConfigError::Invalid { path, errors })?;
    Ok(secrets)
}

pub fn save_secrets(data_dir: &Path, secrets: &Secrets) -> Result<(), ConfigError> {
    let path = data_dir.join(SECRETS_FILE);
    secrets.validate().map_err(|errors| ConfigError::Invalid {
        path: path.clone(),
        errors,
    })?;
    save_private(&path, secrets)
}

pub fn load_users(data_dir: &Path) -> Result<Users, ConfigError> {
    let path = data_dir.join(USERS_FILE);
    let users: Users = load_private(&path)?;
    users
        .validate()
        .map_err(|errors| ConfigError::Invalid { path, errors })?;
    Ok(users)
}

pub fn save_users(data_dir: &Path, users: &Users) -> Result<(), ConfigError> {
    let path = data_dir.join(USERS_FILE);
    users.validate().map_err(|errors| ConfigError::Invalid {
        path: path.clone(),
        errors,
    })?;
    save_private(&path, users)
}

/// a missing file is the empty default
fn load_private<T: DeserializeOwned + Default>(path: &Path) -> Result<T, ConfigError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => {
            return Err(ConfigError::Io {
                path: path.to_owned(),
                source: e,
            });
        }
    };
    toml::from_str(&text).map_err(|e| ConfigError::Parse {
        path: path.to_owned(),
        message: e.to_string(),
    })
}

// Secrets and users are written by the server only (admin web app, CLI), so
// plain serialization is fine here; unlike config.toml, no hand edits to keep.
fn save_private<T: Serialize>(path: &Path, value: &T) -> Result<(), ConfigError> {
    let text = toml::to_string(value).map_err(|e| ConfigError::Parse {
        path: path.to_owned(),
        message: e.to_string(),
    })?;
    write_atomic(path, text.as_bytes(), PRIVATE_MODE).map_err(ConfigError::io(path))
}
