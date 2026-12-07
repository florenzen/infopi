// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use infokiosk_protocol::admin::{BLANK_TIMEOUT_RANGE, GeneralSettings};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::auth::use_auth;
use crate::config::use_config;
use crate::errors::{ErrorText, FormError, ServerFieldError};
use crate::i18n::{self, LANGUAGES, use_i18n};

#[component]
pub fn Settings() -> impl IntoView {
    let i18n = use_i18n();
    let config = use_config();
    // out here, the form is rebuilt from the saved config
    let saved = RwSignal::new(false);
    view! {
        <section class="card">
            <h1>{move || i18n.t("settings-title")}</h1>
            {move || match config.get() {
                None => view! { <p class="muted">{i18n.t("status-loading")}</p> }.into_any(),
                Some(Err(error)) => view! { <ErrorText error /> }.into_any(),
                Some(Ok(current)) => {
                    view! { <GeneralForm general=current.general saved /> }.into_any()
                }
            }}
            <Show when=move || saved.get()>
                <p class="success" role="status">
                    {move || i18n.t("settings-saved")}
                </p>
            </Show>
        </section>
        <ServerInfo />
    }
}

#[component]
fn GeneralForm(general: GeneralSettings, saved: RwSignal<bool>) -> impl IntoView {
    let i18n = use_i18n();
    let auth = use_auth();
    let config = use_config();
    let language = RwSignal::new(i18n::code(general.language).to_owned());
    let time_zone = RwSignal::new(general.time_zone);
    let timeout = RwSignal::new(general.blank_timeout_seconds.to_string());
    let error = RwSignal::new(None::<api::Error>);
    let pending = RwSignal::new(false);
    let zones = LocalResource::new(move || async move {
        auth.check(api::time_zones().await).unwrap_or_default()
    });

    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        error.set(None);
        saved.set(false);
        let code = language.get_untracked();
        let general = GeneralSettings {
            language: LANGUAGES
                .into_iter()
                .find(|&l| i18n::code(l) == code)
                .unwrap_or_default(),
            time_zone: time_zone.get_untracked().trim().to_owned(),
            // the browser checks the range, the server again; 0 gets its error message
            blank_timeout_seconds: timeout.get_untracked().trim().parse().unwrap_or(0),
        };
        pending.set(true);
        spawn_local(async move {
            let result = api::set_general(general).await;
            pending.set(false);
            match config.apply(result) {
                Ok(()) => saved.set(true),
                Err(e) => error.set(Some(e)),
            }
        });
    };

    view! {
        <form on:submit=submit>
            <label>
                {move || i18n.t("settings-language")}
                <select bind:value=language>
                    {LANGUAGES
                        .map(|l| {
                            let code = i18n::code(l);
                            let selected = language.get_untracked() == code;
                            view! {
                                <option value=code selected=selected>
                                    {move || i18n.t(&format!("language-{code}"))}
                                </option>
                            }
                        })}
                </select> <ServerFieldError error field="language" />
            </label>
            <label>
                {move || i18n.t("settings-time-zone")}
                <input
                    type="text"
                    list="time-zones"
                    autocomplete="off"
                    autocapitalize="none"
                    spellcheck="false"
                    required
                    bind:value=time_zone
                /> <span class="hint">{move || i18n.t("settings-time-zone-hint")}</span>
                <datalist id="time-zones">
                    {move || {
                        zones
                            .get()
                            .unwrap_or_default()
                            .into_iter()
                            .map(|zone| view! { <option value=zone></option> })
                            .collect_view()
                    }}
                </datalist> <ServerFieldError error field="time_zone" />
            </label>
            <label>
                {move || i18n.t("settings-blank-timeout")}
                <input
                    type="number"
                    inputmode="numeric"
                    min=*BLANK_TIMEOUT_RANGE.start()
                    max=*BLANK_TIMEOUT_RANGE.end()
                    required
                    bind:value=timeout
                /> <span class="hint">{move || i18n.t("settings-blank-timeout-hint")}</span>
                <ServerFieldError error field="blank_timeout_seconds" />
            </label>
            <FormError error />
            <button type="submit" class="primary" disabled=pending>
                {move || i18n.t("save")}
            </button>
        </form>
    }
}

#[component]
fn ServerInfo() -> impl IntoView {
    let i18n = use_i18n();
    let auth = use_auth();
    let info = LocalResource::new(move || async move { auth.check(api::server_info().await) });
    view! {
        <section class="card">
            <h2>{move || i18n.t("home-server")}</h2>
            {move || {
                info.get()
                    .map(|result| match result {
                        Ok(info) => {
                            view! {
                                <p>
                                    {move || {
                                        i18n.t_with(
                                            "home-version",
                                            [
                                                ("version", info.version.clone().into()),
                                                ("api", info.display_api_version.into()),
                                            ],
                                        )
                                    }}
                                </p>
                            }
                                .into_any()
                        }
                        Err(error) => view! { <ErrorText error /> }.into_any(),
                    })
            }}
        </section>
    }
}
