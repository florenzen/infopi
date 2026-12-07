// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! admin sessions, login rate limiting and the `Origin` check

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::header::{COOKIE, HOST, ORIGIN};
use axum::http::{HeaderMap, HeaderValue, Method, Uri};
use serde::{Deserialize, Serialize};

use crate::config::{User, create_private_dir, write_atomic};
use crate::users::password_salt;

pub const SESSIONS_DIR: &str = "sessions";
pub const SESSION_COOKIE: &str = "infokiosk-session";
pub const SESSION_LIFETIME: Duration = Duration::from_secs(30 * 24 * 3600);
/// a session in use is extended, but its file is rewritten at most once a day
const RENEW_AFTER: Duration = Duration::from_secs(24 * 3600);

pub const MAX_FAILED_LOGINS: usize = 5;
pub const FAILED_LOGIN_WINDOW: Duration = Duration::from_secs(15 * 60);
/// bounds the limiter's memory; a LAN has far fewer clients
const MAX_TRACKED_CLIENTS: usize = 10_000;

/// replaceable in tests, to let sessions and rate limits expire
pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> SystemTime;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// 256 random bits as 64 hex digits; also the session's file name
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionId(String);

impl SessionId {
    fn generate() -> Self {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).expect("the OS random number generator is available");
        Self(bytes.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// only this exact format, so a cookie value can never name another file
    fn parse(text: &str) -> Option<Self> {
        (text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
            .then(|| Self(text.to_owned()))
    }

    pub fn from_headers(headers: &HeaderMap) -> Option<Self> {
        headers
            .get_all(COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(';'))
            .filter_map(|pair| pair.trim().split_once('='))
            .find(|(name, _)| *name == SESSION_COOKIE)
            .and_then(|(_, value)| Self::parse(value))
    }

    pub fn cookie(&self) -> HeaderValue {
        HeaderValue::from_str(&format!(
            "{SESSION_COOKIE}={}; Path=/; Max-Age={}; Secure; HttpOnly; SameSite=Strict",
            self.0,
            SESSION_LIFETIME.as_secs()
        ))
        .expect("hex digits and ASCII")
    }
}

pub fn clear_cookie() -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Strict"
    ))
    .expect("ASCII")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub user: String,
    /// salt of the password hash at login; a new password ends the session
    pub salt: String,
    /// unix seconds
    pub expires: u64,
}

impl Session {
    pub fn new(user: &User, now: SystemTime) -> Option<Self> {
        Some(Self {
            user: user.name.clone(),
            salt: password_salt(user)?,
            expires: seconds(now + SESSION_LIFETIME),
        })
    }

    pub fn belongs_to(&self, user: &User) -> bool {
        self.user == user.name && password_salt(user).as_deref() == Some(self.salt.as_str())
    }

    pub fn needs_renewal(&self, now: SystemTime) -> bool {
        self.expires < seconds(now + SESSION_LIFETIME - RENEW_AFTER)
    }
}

/// one JSON file per session in `sessions/`, so sessions survive restarts
#[derive(Debug, Clone)]
pub struct SessionStore {
    dir: PathBuf,
}

impl SessionStore {
    pub fn open(data_dir: &Path) -> io::Result<Self> {
        let dir = data_dir.join(SESSIONS_DIR);
        create_private_dir(&dir)?;
        Ok(Self { dir })
    }

    fn path(&self, id: &SessionId) -> PathBuf {
        self.dir.join(format!("{}.json", id.0))
    }

    pub fn create(&self, session: &Session) -> io::Result<SessionId> {
        let id = SessionId::generate();
        self.save(&id, session)?;
        Ok(id)
    }

    pub fn save(&self, id: &SessionId, session: &Session) -> io::Result<()> {
        let json = serde_json::to_vec(session).map_err(io::Error::other)?;
        write_atomic(&self.path(id), &json, 0o600)
    }

    /// expired and unreadable sessions are removed
    pub fn load(&self, id: &SessionId, now: SystemTime) -> io::Result<Option<Session>> {
        let path = self.path(id);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        match serde_json::from_slice::<Session>(&bytes) {
            Ok(session) if session.expires > seconds(now) => Ok(Some(session)),
            _ => {
                self.delete(id)?;
                Ok(None)
            }
        }
    }

    pub fn delete(&self, id: &SessionId) -> io::Result<()> {
        match fs::remove_file(self.path(id)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// removes expired and unreadable sessions; returns how many are left
    pub fn purge(&self, now: SystemTime) -> io::Result<usize> {
        let mut left = 0;
        for entry in fs::read_dir(&self.dir)? {
            let name = entry?.file_name();
            let id = name
                .to_str()
                .and_then(|name| name.strip_suffix(".json"))
                .and_then(SessionId::parse);
            match id {
                Some(id) => left += usize::from(self.load(&id, now)?.is_some()),
                // leftovers like temporary files of an interrupted write
                None => fs::remove_file(self.dir.join(&name))?,
            }
        }
        Ok(left)
    }
}

/// Counts failed logins per client IP in a sliding window. An attempt counts as failed
/// until it succeeds, so parallel guesses cannot slip past the limit.
#[derive(Default)]
pub struct LoginLimiter {
    attempts: Mutex<HashMap<IpAddr, VecDeque<SystemTime>>>,
}

impl LoginLimiter {
    /// Err with the time until the next attempt is allowed
    pub fn begin(&self, client: IpAddr, now: SystemTime) -> Result<(), Duration> {
        let mut attempts = self.attempts.lock().expect("not poisoned");
        if attempts.len() >= MAX_TRACKED_CLIENTS {
            attempts.retain(|_, times| {
                prune(times, now);
                !times.is_empty()
            });
        }
        let times = attempts.entry(client).or_default();
        prune(times, now);
        if times.len() >= MAX_FAILED_LOGINS {
            let oldest = times.front().copied().unwrap_or(now);
            let wait = (oldest + FAILED_LOGIN_WINDOW)
                .duration_since(now)
                .unwrap_or_default();
            return Err(wait.max(Duration::from_secs(1)));
        }
        times.push_back(now);
        Ok(())
    }

    pub fn succeeded(&self, client: IpAddr) {
        self.attempts.lock().expect("not poisoned").remove(&client);
    }
}

fn prune(times: &mut VecDeque<SystemTime>, now: SystemTime) {
    while times
        .front()
        .is_some_and(|&time| time + FAILED_LOGIN_WINDOW <= now)
    {
        times.pop_front();
    }
}

/// Requests that change something must come from the app's own pages. Browsers send
/// `Origin` with them, and it has to match the host the request went to or an origin
/// allowed explicitly (the dev server of `trunk serve`, which proxies to this one).
pub fn origin_allowed(method: &Method, uri: &Uri, headers: &HeaderMap, allowed: &[String]) -> bool {
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return true;
    }
    let Some(origin) = headers.get(ORIGIN).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    if allowed.iter().any(|allowed| allowed == origin) {
        return true;
    }
    // HTTP/2 carries the host in the URI instead of a Host header
    let host = headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| uri.authority().map(|a| a.as_str()));
    host.is_some_and(|host| origin.strip_prefix("https://") == Some(host))
}
