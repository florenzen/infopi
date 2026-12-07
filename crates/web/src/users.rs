// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use infokiosk_protocol::admin::{UserSummary, password_problem};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::auth::use_auth;
use crate::errors::{ErrorText, FieldError, FormError};
use crate::i18n::use_i18n;

#[component]
pub fn Users() -> impl IntoView {
    let i18n = use_i18n();
    let auth = use_auth();
    let users = LocalResource::new(move || async move { auth.check(api::users().await) });
    let remove_error = RwSignal::new(None::<api::Error>);

    let remove = move |name: String| {
        let question =
            untrack(|| i18n.t_with("users-remove-confirm", [("name", name.clone().into())]));
        let confirmed = window().confirm_with_message(&question).unwrap_or(false);
        if !confirmed {
            return;
        }
        remove_error.set(None);
        spawn_local(async move {
            match auth.check(api::remove_user(name).await) {
                Ok(()) => users.refetch(),
                Err(e) => remove_error.set(Some(e)),
            }
        });
    };

    view! {
        <section class="card">
            <h1>{move || i18n.t("users-title")}</h1>
            <Suspense fallback=move || {
                view! { <p class="muted">{move || i18n.t("status-loading")}</p> }
            }>
                {move || {
                    users
                        .get()
                        .map(|result| match result {
                            Ok(list) => view! { <UserList list remove /> }.into_any(),
                            Err(error) => view! { <ErrorText error /> }.into_any(),
                        })
                }}
            </Suspense>
            <FormError error=remove_error />
        </section>
        <AddUser on_added=move || users.refetch() />
    }
}

#[component]
fn UserList(
    list: Vec<UserSummary>,
    remove: impl Fn(String) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let i18n = use_i18n();
    let auth = use_auth();
    let me = auth
        .session_untracked()
        .map(|info| info.username)
        .unwrap_or_default();
    let last = list.len() == 1;
    view! {
        <ul class="users">
            {list
                .into_iter()
                .map(|user| {
                    let itself = user.name == me;
                    let name = user.name.clone();
                    view! {
                        <li>
                            <span class="name">{user.name.clone()}</span>
                            <Show when=move || itself>
                                <span class="badge">{move || i18n.t("users-you")}</span>
                            </Show>
                            <Show when=move || user.must_change>
                                <span class="badge muted">
                                    {move || i18n.t("users-must-change")}
                                </span>
                            </Show>
                            // removing yourself would end your own session; another user can do it
                            <Show when=move || !itself && !last>
                                <button
                                    class="danger"
                                    on:click={
                                        let name = name.clone();
                                        move |_| remove(name.clone())
                                    }
                                >
                                    {move || i18n.t("users-remove")}
                                </button>
                            </Show>
                        </li>
                    }
                })
                .collect_view()}
        </ul>
    }
}

#[component]
fn AddUser(on_added: impl Fn() + Copy + Send + Sync + 'static) -> impl IntoView {
    let i18n = use_i18n();
    let auth = use_auth();
    let name = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let error = RwSignal::new(None::<api::Error>);
    let added = RwSignal::new(None::<String>);
    let local_problem = RwSignal::new(None);

    let field = move |field: &'static str| {
        Signal::derive(move || error.get().and_then(|error| error.field(field)))
    };
    let password_error =
        Signal::derive(move || local_problem.get().or_else(|| field("password").get()));

    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        error.set(None);
        added.set(None);
        let (user, secret) = (
            name.get_untracked().trim().to_owned(),
            password.get_untracked(),
        );
        local_problem.set(password_problem(&user, &secret));
        if local_problem.get_untracked().is_some() {
            return;
        }
        pending.set(true);
        spawn_local(async move {
            match auth.check(api::add_user(user, secret).await) {
                Ok(user) => {
                    name.set(String::new());
                    password.set(String::new());
                    added.set(Some(user.name));
                    on_added();
                }
                Err(e) => error.set(Some(e)),
            }
            pending.set(false);
        });
    };

    view! {
        <section class="card">
            <h2>{move || i18n.t("users-add-title")}</h2>
            <form on:submit=submit>
                <label>
                    {move || i18n.t("users-name")}
                    <input
                        type="text"
                        autocomplete="off"
                        autocapitalize="none"
                        spellcheck="false"
                        required
                        bind:value=name
                    /> <span class="hint">{move || i18n.t("users-name-rules")}</span>
                    <FieldError code=field("name") />
                </label>
                <label>
                    {move || i18n.t("users-initial-password")}
                    <input
                        type="password"
                        autocomplete="new-password"
                        required
                        bind:value=password
                    /> <span class="hint">{move || i18n.t("users-initial-password-hint")}</span>
                    <FieldError code=password_error />
                </label>
                <FormError error />
                {move || {
                    added
                        .get()
                        .map(|name| {
                            view! {
                                <p class="success" role="status">
                                    {i18n.t_with("users-added", [("name", name.into())])}
                                </p>
                            }
                        })
                }}
                <button type="submit" class="primary" disabled=pending>
                    {move || i18n.t("users-add")}
                </button>
            </form>
        </section>
    }
}
