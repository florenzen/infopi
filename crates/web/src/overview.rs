// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use infokiosk_protocol::admin::{AdminPage, AdminPane, MovePane, PageInput, PaneTypeInfo};
use leptos::prelude::*;
use leptos_router::components::A;

use crate::api;
use crate::config::{pane_types, use_config};
use crate::errors::{ErrorText, FormError, ServerFieldError};
use crate::i18n::use_i18n;

type PaneTypes = Signal<Vec<PaneTypeInfo>>;

pub fn type_name(types: &[PaneTypeInfo], id: &str) -> String {
    types
        .iter()
        .find(|info| info.id == id)
        .map_or_else(|| id.to_owned(), |info| info.name.clone())
}

#[component]
pub fn Overview() -> impl IntoView {
    let i18n = use_i18n();
    let config = use_config();
    let types = pane_types();
    let types: PaneTypes =
        Signal::derive(move || types.get().and_then(Result::ok).unwrap_or_default());
    let error = RwSignal::new(None::<api::Error>);

    view! {
        <h1 class="page-title">{move || i18n.t("overview-title")}</h1>
        <FormError error />
        {move || match config.get() {
            None => view! { <p class="muted">{i18n.t("status-loading")}</p> }.into_any(),
            Some(Err(error)) => view! { <ErrorText error /> }.into_any(),
            Some(Ok(current)) => {
                let count = current.pages.len();
                view! {
                    <Show when=move || count == 0>
                        <p class="muted">{move || i18n.t("overview-no-pages")}</p>
                    </Show>
                    {current
                        .pages
                        .into_iter()
                        .enumerate()
                        .map(|(index, page)| {
                            view! { <PageCard page index count types error /> }
                        })
                        .collect_view()}
                }
                    .into_any()
            }
        }}
        <AddPage />
    }
}

#[component]
fn PageCard(
    page: AdminPage,
    index: usize,
    count: usize,
    types: PaneTypes,
    error: RwSignal<Option<api::Error>>,
) -> impl IntoView {
    let i18n = use_i18n();
    let config = use_config();
    let editing = RwSignal::new(false);
    let id = StoredValue::new(page.id.clone());
    let move_to = move |target: usize| {
        let id = id.get_value();
        config.run(error, api::move_page(id, target));
    };
    let remove = move |_| {
        config.run(error, api::remove_page(id.get_value()));
    };
    let empty = page.panes.is_empty();
    let pane_count = page.panes.len();
    let title = page.title.clone();
    let enabled = page.enabled;

    view! {
        <section class="card page" class:disabled=!enabled>
            <div class="row">
                <h2>{page.title.clone()}</h2>
                <Show when=move || !enabled>
                    <span class="badge muted">{move || i18n.t("overview-disabled")}</span>
                </Show>
                <div class="actions">
                    <MoveButtons index count move_to />
                    <button
                        aria-expanded=move || editing.get().to_string()
                        on:click=move |_| editing.update(|on| *on = !*on)
                    >
                        {move || i18n.t("overview-edit-page")}
                    </button>
                    // pages with panes can't be deleted, so no pane is lost by a slip
                    <Show when=move || empty>
                        <button class="danger" on:click=remove>
                            {move || i18n.t("overview-delete-page")}
                        </button>
                    </Show>
                </div>
            </div>
            <Show when=move || editing.get()>
                <EditPage id=id.get_value() title=title.clone() enabled editing />
            </Show>
            <ul class="panes">
                {page
                    .panes
                    .into_iter()
                    .enumerate()
                    .map(|(index, pane)| {
                        view! {
                            <PaneRow pane page=id.get_value() index count=pane_count types error />
                        }
                    })
                    .collect_view()}
            </ul>
            <A href=format!("/pages/{}/new", page.id) attr:class="button">
                {move || i18n.t("overview-add-pane")}
            </A>
        </section>
    }
}

#[component]
fn PaneRow(
    pane: AdminPane,
    page: String,
    index: usize,
    count: usize,
    types: PaneTypes,
    error: RwSignal<Option<api::Error>>,
) -> impl IntoView {
    let i18n = use_i18n();
    let config = use_config();
    let id = StoredValue::new(pane.id.clone());
    let page = StoredValue::new(page);
    let move_to = move |target: usize| {
        let target = MovePane {
            page: page.get_value(),
            index: target,
        };
        config.run(error, api::move_pane(id.get_value(), target));
    };
    let pane_type = pane.pane_type.clone();
    let type_label = Signal::derive(move || type_name(&types.get(), &pane_type));
    let title = pane.title.clone();
    let has_title = title.is_some();
    let enabled = pane.enabled;

    view! {
        <li class="pane" class:disabled=!enabled>
            <A href=format!("/panes/{}", pane.id) attr:class="name">
                {move || title.clone().unwrap_or_else(|| type_label.get())}
            </A>
            <Show when=move || has_title>
                <span class="muted">{type_label}</span>
            </Show>
            <Show when=move || !enabled>
                <span class="badge muted">{move || i18n.t("overview-disabled")}</span>
            </Show>
            <div class="actions">
                <MoveButtons index count move_to />
            </div>
        </li>
    }
}

#[component]
fn MoveButtons(
    index: usize,
    count: usize,
    move_to: impl Fn(usize) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let i18n = use_i18n();
    let (first, last) = (index == 0, index + 1 >= count);
    view! {
        <button
            aria-label=move || i18n.t("move-up")
            title=move || i18n.t("move-up")
            disabled=first
            on:click=move |_| move_to(index - 1)
        >
            "↑"
        </button>
        <button
            aria-label=move || i18n.t("move-down")
            title=move || i18n.t("move-down")
            disabled=last
            on:click=move |_| move_to(index + 1)
        >
            "↓"
        </button>
    }
}

#[component]
fn PageFields(
    title: RwSignal<String>,
    enabled: RwSignal<bool>,
    error: RwSignal<Option<api::Error>>,
) -> impl IntoView {
    let i18n = use_i18n();
    view! {
        <label>
            {move || i18n.t("page-title")} <input type="text" required bind:value=title />
            <ServerFieldError error field="title" />
        </label>
        <label class="check">
            <input type="checkbox" bind:checked=enabled />
            {move || i18n.t("page-enabled")}
        </label>
    }
}

#[component]
fn EditPage(id: String, title: String, enabled: bool, editing: RwSignal<bool>) -> impl IntoView {
    let i18n = use_i18n();
    let config = use_config();
    let title = RwSignal::new(title);
    let enabled = RwSignal::new(enabled);
    let error = RwSignal::new(None::<api::Error>);
    let id = StoredValue::new(id);
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let input = PageInput {
            title: title.get_untracked().trim().to_owned(),
            enabled: enabled.get_untracked(),
        };
        config.run(error, api::update_page(id.get_value(), input));
    };
    view! {
        <form class="inline" on:submit=submit>
            <PageFields title enabled error />
            <FormError error />
            <div class="actions">
                <button type="submit" class="primary">
                    {move || i18n.t("save")}
                </button>
                <button type="button" on:click=move |_| editing.set(false)>
                    {move || i18n.t("cancel")}
                </button>
            </div>
        </form>
    }
}

#[component]
fn AddPage() -> impl IntoView {
    let i18n = use_i18n();
    let config = use_config();
    let title = RwSignal::new(String::new());
    let enabled = RwSignal::new(true);
    let error = RwSignal::new(None::<api::Error>);
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let input = PageInput {
            title: title.get_untracked().trim().to_owned(),
            enabled: enabled.get_untracked(),
        };
        error.set(None);
        leptos::task::spawn_local(async move {
            let result = api::add_page(input).await;
            match config.apply(result) {
                Ok(()) => title.set(String::new()),
                Err(e) => error.set(Some(e)),
            }
        });
    };
    view! {
        <section class="card">
            <h2>{move || i18n.t("overview-add-page")}</h2>
            <form on:submit=submit>
                <PageFields title enabled error />
                <FormError error />
                <button type="submit" class="primary">
                    {move || i18n.t("add")}
                </button>
            </form>
        </section>
    }
}
