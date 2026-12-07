// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use infokiosk_protocol::admin::{AdminConfig, AdminPage, AdminPane, PaneTypeInfo};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::auth::{Auth, use_auth};
use crate::i18n::use_i18n;

/// The config as the server last sent it. Every change answers with the whole new
/// config, so all pages show the same state without reloading.
#[derive(Debug, Clone, Copy)]
pub struct ConfigState {
    current: RwSignal<Option<Result<AdminConfig, api::Error>>>,
    // kept here: handlers call `apply` after an await, where there is no context
    auth: Auth,
}

impl ConfigState {
    pub fn get(&self) -> Option<Result<AdminConfig, api::Error>> {
        self.current.get()
    }

    pub fn loaded(&self) -> Option<AdminConfig> {
        self.current.get().and_then(Result::ok)
    }

    /// loads the config, unless it is there already
    pub fn ensure(&self) {
        if matches!(self.current.get_untracked(), Some(Ok(_))) {
            return;
        }
        let state = *self;
        spawn_local(async move {
            let result = state.auth.check(api::config().await);
            state.current.set(Some(result));
        });
    }

    /// takes the answer to a change: the new config, or the error for the form
    pub fn apply(&self, result: Result<AdminConfig, api::Error>) -> Result<(), api::Error> {
        let result = self.auth.check(result);
        result.map(|config| self.current.set(Some(Ok(config))))
    }

    /// sends a change in the background; a failure ends up in `error`
    pub fn run(
        &self,
        error: RwSignal<Option<api::Error>>,
        change: impl Future<Output = Result<AdminConfig, api::Error>> + 'static,
    ) {
        let state = *self;
        error.set(None);
        spawn_local(async move {
            if let Err(e) = state.apply(change.await) {
                error.set(Some(e));
            }
        });
    }
}

pub fn provide() {
    provide_context(ConfigState {
        current: RwSignal::new(None),
        auth: use_auth(),
    });
}

/// the config, loaded on first use
pub fn use_config() -> ConfigState {
    let state = expect_context::<ConfigState>();
    state.ensure();
    state
}

/// the registered pane types, with names and labels in the UI language
pub fn pane_types() -> LocalResource<Result<Vec<PaneTypeInfo>, api::Error>> {
    let i18n = use_i18n();
    let auth = use_auth();
    LocalResource::new(move || {
        // refetched when the language changes, the server translates the texts
        i18n.language.track();
        async move { auth.check(api::pane_types().await) }
    })
}

pub fn find_pane(config: &AdminConfig, id: &str) -> Option<(AdminPage, AdminPane)> {
    config.pages.iter().find_map(|page| {
        page.panes
            .iter()
            .find(|pane| pane.id == id)
            .map(|pane| (page.clone(), pane.clone()))
    })
}
