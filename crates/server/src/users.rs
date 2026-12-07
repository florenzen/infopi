// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! the admin users in `users.toml`, shared by the web app and the `user` CLI commands

use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use infokiosk_protocol::admin::{ErrorCode, password_problem};

use crate::config::{ConfigError, User, Users, is_valid_id, load_users, save_users};

const LOCK_FILE: &str = "users.lock";

#[derive(Debug, thiserror::Error)]
pub enum UserError {
    #[error("{}", .0.message())]
    Rejected(ErrorCode),
    #[error(transparent)]
    Storage(#[from] ConfigError),
    #[error("{path}: {source}")]
    Lock {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl UserError {
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::Rejected(code) => *code,
            Self::Storage(_) | Self::Lock { .. } => ErrorCode::Internal,
        }
    }
}

#[derive(Debug, Clone)]
pub struct UserStore {
    data_dir: PathBuf,
}

impl UserStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            data_dir: data_dir.to_owned(),
        }
    }

    /// read fresh each time, so changes by the CLI apply at once
    pub fn load(&self) -> Result<Users, ConfigError> {
        load_users(&self.data_dir)
    }

    pub fn get(&self, name: &str) -> Result<Option<User>, ConfigError> {
        Ok(self
            .load()?
            .users
            .into_iter()
            .find(|user| user.name == name))
    }

    /// hashes the password: slow on purpose, so not for an async worker thread
    pub fn add(&self, name: &str, password: &str, must_change: bool) -> Result<(), UserError> {
        if !is_valid_id(name) {
            return Err(UserError::Rejected(ErrorCode::InvalidUserName));
        }
        check_password(name, password)?;
        let password_hash = hash_password(password);
        self.modify(|users| {
            if users.users.iter().any(|user| user.name == name) {
                return Err(UserError::Rejected(ErrorCode::UserExists));
            }
            users.users.push(User {
                name: name.to_owned(),
                password_hash,
                must_change,
            });
            Ok(())
        })
    }

    /// Also ends the user's sessions, which are bound to the password's salt.
    /// Hashes the password, see [`Self::add`].
    pub fn set_password(
        &self,
        name: &str,
        password: &str,
        must_change: bool,
    ) -> Result<User, UserError> {
        check_password(name, password)?;
        let password_hash = hash_password(password);
        self.modify(|users| {
            let user = users
                .users
                .iter_mut()
                .find(|user| user.name == name)
                .ok_or(UserError::Rejected(ErrorCode::NoSuchUser))?;
            user.password_hash = password_hash;
            user.must_change = must_change;
            Ok(user.clone())
        })
    }

    pub fn remove(&self, name: &str) -> Result<(), UserError> {
        self.modify(|users| {
            let index = users
                .users
                .iter()
                .position(|user| user.name == name)
                .ok_or(UserError::Rejected(ErrorCode::NoSuchUser))?;
            if users.users.len() == 1 {
                return Err(UserError::Rejected(ErrorCode::LastUser));
            }
            users.users.remove(index);
            Ok(())
        })
    }

    /// load, change and save under an exclusive lock, so the server and the CLI don't lose each other's changes
    fn modify<T>(
        &self,
        change: impl FnOnce(&mut Users) -> Result<T, UserError>,
    ) -> Result<T, UserError> {
        let path = self.data_dir.join(LOCK_FILE);
        let lock_error = |source| UserError::Lock {
            path: path.clone(),
            source,
        };
        let lock: File = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)
            .map_err(lock_error)?;
        lock.lock().map_err(lock_error)?;
        let mut users = self.load()?;
        let result = change(&mut users)?;
        save_users(&self.data_dir, &users)?;
        Ok(result)
    }
}

fn check_password(name: &str, password: &str) -> Result<(), UserError> {
    match password_problem(name, password) {
        Some(code) => Err(UserError::Rejected(code)),
        None => Ok(()),
    }
}

/// argon2id with the crate's defaults (19 MiB, 2 passes), the OWASP recommendation
pub fn hash_password(password: &str) -> String {
    Argon2::default()
        .hash_password(password.as_bytes())
        .expect("hashing with default parameters and a random salt does not fail")
        .to_string()
}

/// Verifies against a dummy hash without a user, so the answer takes as long either way
/// and does not tell which user names exist. Slow on purpose, see [`UserStore::add`].
pub fn verify_password(user: Option<&User>, password: &str) -> bool {
    static DUMMY: LazyLock<String> = LazyLock::new(|| hash_password("no user has this password"));
    let hash = user.map_or(DUMMY.as_str(), |user| user.password_hash.as_str());
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
        && user.is_some()
}

/// changes with every new password, so a session remembers which password it was made with
pub fn password_salt(user: &User) -> Option<String> {
    let parsed = PasswordHash::new(&user.password_hash).ok()?;
    Some(parsed.salt?.to_string())
}

/// 4 groups of 4 characters without look-alikes (about 79 bits), easy to type on a phone
pub fn random_password() -> String {
    const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut chars = Vec::with_capacity(16);
    while chars.len() < 16 {
        let mut byte = [0u8];
        getrandom::fill(&mut byte).expect("the OS random number generator is available");
        // rejection sampling, so every character is equally likely
        let limit = 256 - 256 % ALPHABET.len();
        if usize::from(byte[0]) < limit {
            chars.push(ALPHABET[usize::from(byte[0]) % ALPHABET.len()]);
        }
    }
    chars
        .chunks(4)
        .map(|group| String::from_utf8_lossy(group).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}
