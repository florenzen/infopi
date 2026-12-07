// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use infokiosk_protocol::admin::paths;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::auth::{AuthState, use_auth};
use crate::errors::FormError;
use crate::i18n::use_i18n;

#[component]
pub fn Login() -> impl IntoView {
    let i18n = use_i18n();
    let auth = use_auth();
    let username = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let error = RwSignal::new(None::<api::Error>);

    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        pending.set(true);
        let (name, secret) = (username.get_untracked(), password.get_untracked());
        spawn_local(async move {
            match api::login(name.trim().to_owned(), secret).await {
                Ok(info) => {
                    password.set(String::new());
                    // the guard then leaves the login page
                    auth.state.set(AuthState::LoggedIn(info));
                }
                Err(e) => error.set(Some(e)),
            }
            pending.set(false);
        });
    };

    view! {
        <section class="card narrow">
            <h1>{move || i18n.t("login-title")}</h1>
            <form on:submit=submit>
                <label>
                    {move || i18n.t("login-username")}
                    <input
                        type="text"
                        name="username"
                        autocomplete="username"
                        autocapitalize="none"
                        spellcheck="false"
                        required
                        bind:value=username
                    />
                </label>
                <label>
                    {move || i18n.t("login-password")}
                    <input
                        type="password"
                        name="password"
                        autocomplete="current-password"
                        required
                        bind:value=password
                    />
                </label>
                <FormError error />
                <button type="submit" class="primary" disabled=pending>
                    {move || i18n.t("login-submit")}
                </button>
            </form>
        </section>
        <section class="card narrow">
            <h2>{move || i18n.t("login-certificate-title")}</h2>
            <p class="muted">{move || i18n.t("login-certificate-text")}</p>
            <a href=paths::CA_CERT download="infokiosk-ca.crt" rel="external">
                {move || i18n.t("login-certificate-link")}
            </a>
        </section>
    }
}
