// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use infokiosk_protocol::admin::{MIN_PASSWORD_LENGTH, password_problem};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::auth::{AuthState, use_auth};
use crate::errors::{FieldError, FormError};
use crate::i18n::use_i18n;

#[component]
pub fn ChangePassword() -> impl IntoView {
    let i18n = use_i18n();
    let auth = use_auth();
    let forced = move || auth.session().is_some_and(|info| info.must_change);
    let current = RwSignal::new(String::new());
    let new = RwSignal::new(String::new());
    let repeated = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let done = RwSignal::new(false);
    let error = RwSignal::new(None::<api::Error>);
    // checked here as well, so mistakes show before sending
    let mismatch = RwSignal::new(false);
    let local_problem = RwSignal::new(None);

    let field = move |name: &'static str| {
        Signal::derive(move || error.get().and_then(|error| error.field(name)))
    };
    let new_error = Signal::derive(move || local_problem.get().or_else(|| field("new").get()));

    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        error.set(None);
        done.set(false);
        let username = auth
            .session_untracked()
            .map(|info| info.username)
            .unwrap_or_default();
        let (old, password) = (current.get_untracked(), new.get_untracked());
        local_problem.set(password_problem(&username, &password));
        mismatch.set(password != repeated.get_untracked());
        if local_problem.get_untracked().is_some() || mismatch.get_untracked() {
            return;
        }
        pending.set(true);
        spawn_local(async move {
            match auth.check(api::change_password(old, password).await) {
                Ok(info) => {
                    for input in [current, new, repeated] {
                        input.set(String::new());
                    }
                    done.set(true);
                    // after a forced change, the guard moves on to the start page
                    auth.state.set(AuthState::LoggedIn(info));
                }
                Err(e) => error.set(Some(e)),
            }
            pending.set(false);
        });
    };

    view! {
        <section class="card narrow">
            <h1>{move || i18n.t("password-title")}</h1>
            <Show when=forced>
                <p class="notice">{move || i18n.t("password-forced")}</p>
            </Show>
            <form on:submit=submit>
                <label>
                    {move || i18n.t("password-current")}
                    <input
                        type="password"
                        autocomplete="current-password"
                        required
                        bind:value=current
                    /> <FieldError code=field("current") />
                </label>
                <label>
                    {move || i18n.t("password-new")}
                    <input type="password" autocomplete="new-password" required bind:value=new />
                    <span class="hint">
                        {move || {
                            i18n.t_with("password-rules", [("min", MIN_PASSWORD_LENGTH.into())])
                        }}
                    </span> <FieldError code=new_error />
                </label>
                <label>
                    {move || i18n.t("password-repeat")}
                    <input
                        type="password"
                        autocomplete="new-password"
                        required
                        bind:value=repeated
                    /> <Show when=move || mismatch.get()>
                        <span class="field-error">{move || i18n.t("error-password-mismatch")}</span>
                    </Show>
                </label>
                <FormError error />
                <Show when=move || done.get()>
                    <p class="success" role="status">
                        {move || i18n.t("password-changed")}
                    </p>
                </Show>
                <button type="submit" class="primary" disabled=pending>
                    {move || i18n.t("password-submit")}
                </button>
            </form>
        </section>
    }
}
