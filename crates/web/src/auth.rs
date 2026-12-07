// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use infokiosk_protocol::admin::{ErrorCode, SessionInfo};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::NavigateOptions;
use leptos_router::hooks::{use_location, use_navigate};

use crate::api;

pub const LOGIN: &str = "/login";
pub const PASSWORD: &str = "/password";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthState {
    /// asking the server, right after the page loaded
    Unknown,
    LoggedOut,
    LoggedIn(SessionInfo),
}

#[derive(Debug, Clone, Copy)]
pub struct Auth {
    pub state: RwSignal<AuthState>,
}

impl Auth {
    pub fn session(&self) -> Option<SessionInfo> {
        match self.state.get() {
            AuthState::LoggedIn(info) => Some(info),
            _ => None,
        }
    }

    /// for event handlers and one-off reads, which must not subscribe to changes
    pub fn session_untracked(&self) -> Option<SessionInfo> {
        match self.state.get_untracked() {
            AuthState::LoggedIn(info) => Some(info),
            _ => None,
        }
    }

    /// passes API results through, noticing an ended session or a required password change
    pub fn check<T>(&self, result: Result<T, api::Error>) -> Result<T, api::Error> {
        match result.as_ref().err().and_then(api::Error::code) {
            Some(ErrorCode::Unauthorized) => self.state.set(AuthState::LoggedOut),
            Some(ErrorCode::PasswordChangeRequired) => self.state.update(|state| {
                if let AuthState::LoggedIn(info) = state {
                    info.must_change = true;
                }
            }),
            _ => {}
        }
        result
    }

    pub fn logout(&self) {
        let auth = *self;
        spawn_local(async move {
            // logged out locally even if the server is gone; the session then expires there
            let _ = api::logout().await;
            auth.state.set(AuthState::LoggedOut);
        });
    }
}

pub fn provide() {
    let auth = Auth {
        state: RwSignal::new(AuthState::Unknown),
    };
    provide_context(auth);
    spawn_local(async move {
        let state = match api::session().await {
            Ok(Some(info)) => AuthState::LoggedIn(info),
            Ok(None) | Err(_) => AuthState::LoggedOut,
        };
        auth.state.set(state);
    });
}

pub fn use_auth() -> Auth {
    expect_context::<Auth>()
}

/// Sends the browser to the page the login state allows: the login page without a
/// session, the password page while a new password is required, else away from login.
pub fn guard() {
    let auth = use_auth();
    let location = use_location();
    let navigate = use_navigate();
    Effect::new(move || {
        let path = location.pathname.get();
        let target = match auth.state.get() {
            AuthState::Unknown => None,
            AuthState::LoggedOut => (path != LOGIN).then_some(LOGIN),
            AuthState::LoggedIn(info) if info.must_change => (path != PASSWORD).then_some(PASSWORD),
            AuthState::LoggedIn(_) => (path == LOGIN).then_some("/"),
        };
        if let Some(target) = target {
            navigate(
                target,
                NavigateOptions {
                    replace: true,
                    ..NavigateOptions::default()
                },
            );
        }
    });
}

/// whether the current page may be shown, so protected pages don't flash before a redirect
pub fn page_allowed() -> Memo<bool> {
    let auth = use_auth();
    let location = use_location();
    Memo::new(move |_| {
        let path = location.pathname.get();
        match auth.state.get() {
            AuthState::Unknown => false,
            AuthState::LoggedOut => path == LOGIN,
            AuthState::LoggedIn(info) if info.must_change => path == PASSWORD,
            AuthState::LoggedIn(_) => path != LOGIN,
        }
    })
}
