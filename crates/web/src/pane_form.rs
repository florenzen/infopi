use std::collections::BTreeMap;

use infokiosk_protocol::admin::{
    AdminPane, FieldInfo, FieldKind, MovePane, NewPane, PaneInput, PaneTypeInfo, SecretChange,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map};
use serde_json::{Map, Value};

use crate::api;
use crate::config::{find_pane, pane_types, use_config};
use crate::errors::{ErrorText, FormError, ServerFieldError};
use crate::i18n::use_i18n;

#[component]
pub fn EditPane() -> impl IntoView {
    let i18n = use_i18n();
    let config = use_config();
    let types = pane_types();
    let params = use_params_map();
    let id = move || params.read().get("id").unwrap_or_default();

    move || {
        let current = match config.get() {
            None => return loading().into_any(),
            Some(Err(error)) => return view! { <ErrorText error /> }.into_any(),
            Some(Ok(current)) => current,
        };
        let types = match types.get() {
            None => return loading().into_any(),
            Some(Err(error)) => return view! { <ErrorText error /> }.into_any(),
            Some(Ok(types)) => types,
        };
        let Some((page, pane)) = find_pane(&current, &id()) else {
            return view! {
                <section class="card">
                    <p class="error">{move || i18n.t("error-no-such-pane")}</p>
                    <A href="/">{move || i18n.t("not-found-back")}</A>
                </section>
            }
            .into_any();
        };
        let Some(info) = types.into_iter().find(|info| info.id == pane.pane_type) else {
            return view! { <p class="error">{move || i18n.t("pane-unknown-type")}</p> }.into_any();
        };
        view! { <PaneForm info page=page.id pane=Some(pane) /> }.into_any()
    }
}

#[component]
pub fn AddPane() -> impl IntoView {
    let i18n = use_i18n();
    let types = pane_types();
    let params = use_params_map();
    let page = move || params.read().get("page").unwrap_or_default();
    let chosen = RwSignal::new(String::new());

    view! {
        <section class="card">
            <h1>{move || i18n.t("pane-add-title")}</h1>
            <label>
                {move || i18n.t("pane-type")} <select bind:value=chosen>
                    <option value="" disabled selected>
                        {move || i18n.t("pane-choose-type")}
                    </option>
                    {move || {
                        types
                            .get()
                            .and_then(Result::ok)
                            .unwrap_or_default()
                            .into_iter()
                            .map(|info| view! { <option value=info.id>{info.name}</option> })
                            .collect_view()
                    }}
                </select>
            </label>
        </section>
        {move || {
            let id = chosen.get();
            types
                .get()
                .and_then(Result::ok)
                .and_then(|types| types.into_iter().find(|info| info.id == id))
                .map(|info| view! { <PaneForm info page=page() pane=None /> })
        }}
    }
}

fn loading() -> impl IntoView {
    let i18n = use_i18n();
    view! { <p class="muted">{move || i18n.t("status-loading")}</p> }
}

/// one input of the generated form; secrets start empty, they are never sent to the browser
#[derive(Clone)]
struct Input {
    field: FieldInfo,
    value: RwSignal<String>,
    /// for a secret that is set: remove it
    clear: RwSignal<bool>,
    secret_set: bool,
    /// the entries of a records field
    rows: RwSignal<Vec<Row>>,
}

/// one entry of a records field
#[derive(Clone)]
struct Row {
    /// stays with the entry when others move, so its inputs keep their state
    key: u64,
    inputs: Vec<Input>,
}

impl Row {
    fn new(fields: &[FieldInfo], values: Option<&Map<String, Value>>) -> Self {
        thread_local! {
            static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        }
        Self {
            key: NEXT.with(|next| next.replace(next.get() + 1)),
            inputs: fields
                .iter()
                .map(|field| {
                    Input::new(field.clone(), values.and_then(|v| v.get(&field.key)), false)
                })
                .collect(),
        }
    }
}

impl Input {
    fn for_pane(field: FieldInfo, pane: Option<&AdminPane>) -> Self {
        let value = pane.and_then(|p| p.settings.get(&field.key));
        let secret_set = pane.is_some_and(|p| p.secrets_set.contains(&field.key));
        Self::new(field, value, secret_set)
    }

    fn new(field: FieldInfo, setting: Option<&Value>, secret_set: bool) -> Self {
        let value = match (&field.kind, setting) {
            (FieldKind::Secret | FieldKind::Records { .. }, _) | (_, None) => String::new(),
            (_, Some(Value::String(text))) => text.clone(),
            (_, Some(Value::Array(items))) => items
                .iter()
                .map(|item| {
                    item.as_str()
                        .map_or_else(|| item.to_string(), str::to_owned)
                })
                .collect::<Vec<_>>()
                .join("\n"),
            (_, Some(other)) => other.to_string(),
        };
        let rows = match (&field.kind, setting) {
            (FieldKind::Records { fields }, Some(Value::Array(items))) => items
                .iter()
                .map(|item| Row::new(fields, item.as_object()))
                .collect(),
            // a required list starts with one empty entry to fill in
            (FieldKind::Records { fields }, None) if field.required => vec![Row::new(fields, None)],
            _ => Vec::new(),
        };
        Self {
            field,
            value: RwSignal::new(value),
            clear: RwSignal::new(false),
            secret_set,
            rows: RwSignal::new(rows),
        }
    }

    /// the setting to send; `None` leaves it out, which removes it
    fn setting(&self) -> Option<Value> {
        let text = self.value.get_untracked();
        let trimmed = text.trim();
        match self.field.kind {
            FieldKind::Secret => None,
            FieldKind::Records { .. } => {
                let rows = self.rows.get_untracked();
                (!rows.is_empty()).then(|| {
                    Value::Array(
                        rows.iter()
                            .map(|row| {
                                Value::Object(
                                    row.inputs
                                        .iter()
                                        .filter_map(|input| {
                                            Some((input.field.key.clone(), input.setting()?))
                                        })
                                        .collect(),
                                )
                            })
                            .collect(),
                    )
                })
            }
            _ if trimmed.is_empty() => None,
            FieldKind::Text | FieldKind::Url | FieldKind::Select { .. } => {
                Some(Value::String(trimmed.to_owned()))
            }
            // the text as it is when it's no number, so the server names the problem
            FieldKind::Integer { .. } => Some(
                trimmed
                    .parse::<i64>()
                    .map_or_else(|_| Value::String(trimmed.to_owned()), Value::from),
            ),
            FieldKind::List => Some(Value::Array(
                trimmed
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(|line| Value::String(line.to_owned()))
                    .collect(),
            )),
        }
    }

    fn secret_change(&self) -> Option<SecretChange> {
        if !matches!(self.field.kind, FieldKind::Secret) {
            return None;
        }
        let value = self.value.get_untracked();
        if !value.is_empty() {
            Some(SecretChange::Set(value))
        } else if self.clear.get_untracked() {
            Some(SecretChange::Clear)
        } else {
            None
        }
    }

    fn error_field(&self) -> String {
        match self.field.kind {
            FieldKind::Secret => format!("secrets.{}", self.field.key),
            _ => format!("settings.{}", self.field.key),
        }
    }
}

#[component]
fn PaneForm(info: PaneTypeInfo, page: String, pane: Option<AdminPane>) -> impl IntoView {
    let i18n = use_i18n();
    let config = use_config();
    let navigate = use_navigate();
    let existing = pane.as_ref().map(|pane| pane.id.clone());
    let is_new = existing.is_none();
    let title = RwSignal::new(
        pane.as_ref()
            .and_then(|pane| pane.title.clone())
            .unwrap_or_default(),
    );
    let enabled = RwSignal::new(pane.as_ref().is_none_or(|pane| pane.enabled));
    let target = RwSignal::new(page.clone());
    let inputs: Vec<Input> = info
        .fields
        .iter()
        .map(|field| Input::for_pane(field.clone(), pane.as_ref()))
        .collect();
    let error = RwSignal::new(None::<api::Error>);
    let pending = RwSignal::new(false);
    let pages = move || {
        config
            .loaded()
            .map(|current| current.pages)
            .unwrap_or_default()
            .into_iter()
            .map(|page| (page.id, page.title))
            .collect::<Vec<_>>()
    };

    let submit = {
        let inputs = inputs.clone();
        let (existing, page, pane_type) = (existing.clone(), page.clone(), info.id.clone());
        let navigate = navigate.clone();
        move |event: leptos::ev::SubmitEvent| {
            event.prevent_default();
            let title = title.get_untracked().trim().to_owned();
            let input = PaneInput {
                title: (!title.is_empty()).then_some(title),
                enabled: enabled.get_untracked(),
                settings: inputs
                    .iter()
                    .filter_map(|input| Some((input.field.key.clone(), input.setting()?)))
                    .collect::<Map<_, _>>(),
                secrets: inputs
                    .iter()
                    .filter_map(|input| Some((input.field.key.clone(), input.secret_change()?)))
                    .collect::<BTreeMap<_, _>>(),
            };
            let (existing, page, pane_type) = (existing.clone(), page.clone(), pane_type.clone());
            let target = target.get_untracked();
            let navigate = navigate.clone();
            error.set(None);
            pending.set(true);
            spawn_local(async move {
                let result = match existing {
                    None => {
                        api::add_pane(
                            target,
                            NewPane {
                                pane_type,
                                pane: input,
                            },
                        )
                        .await
                    }
                    Some(id) => match api::update_pane(id.clone(), input).await {
                        // appended to the other page; `index` is clamped to its end
                        Ok(_) if target != page => {
                            let to = MovePane {
                                page: target,
                                index: usize::MAX,
                            };
                            api::move_pane(id, to).await
                        }
                        other => other,
                    },
                };
                pending.set(false);
                // nothing after this may touch the form, it is replaced by the new config
                match config.apply(result) {
                    Ok(()) => navigate("/", Default::default()),
                    Err(e) => error.set(Some(e)),
                }
            });
        }
    };

    let remove = {
        let navigate = navigate.clone();
        let existing = existing.clone();
        move |_| {
            let Some(id) = existing.clone() else { return };
            let question = untrack(|| i18n.t("pane-delete-confirm"));
            if !window().confirm_with_message(&question).unwrap_or(false) {
                return;
            }
            let navigate = navigate.clone();
            error.set(None);
            spawn_local(async move {
                match config.apply(api::remove_pane(id).await) {
                    Ok(()) => navigate("/", Default::default()),
                    Err(e) => error.set(Some(e)),
                }
            });
        }
    };

    let heading = info.name.clone();
    view! {
        <section class="card">
            <h1>
                {move || {
                    if is_new { i18n.t("pane-new-title") } else { i18n.t("pane-edit-title") }
                }} ": " {heading}
            </h1>
            <form on:submit=submit>
                <label>
                    {move || i18n.t("pane-title")} <input type="text" bind:value=title />
                    <span class="hint">{move || i18n.t("pane-title-hint")}</span>
                    <ServerFieldError error field="title" />
                </label>
                <label class="check">
                    <input type="checkbox" bind:checked=enabled />
                    {move || i18n.t("pane-enabled")}
                </label>
                {inputs
                    .into_iter()
                    .map(|input| {
                        let path = input.error_field();
                        view! { <FieldInput input error path /> }
                    })
                    .collect_view()}
                <label>
                    {move || i18n.t("pane-page")}
                    <select bind:value=target>
                        {move || {
                            pages()
                                .into_iter()
                                .map(|(id, title)| {
                                    let selected = target.get_untracked() == id;
                                    view! {
                                        <option value=id selected=selected>
                                            {title}
                                        </option>
                                    }
                                })
                                .collect_view()
                        }}
                    </select>
                </label>
                <ServerFieldError error field="type" />
                <FormError error />
                <div class="actions">
                    <button type="submit" class="primary" disabled=pending>
                        {move || i18n.t("save")}
                    </button>
                    <A href="/" attr:class="button">
                        {move || i18n.t("cancel")}
                    </A>
                    <Show when=move || !is_new>
                        <button type="button" class="danger" on:click=remove.clone()>
                            {move || i18n.t("pane-delete")}
                        </button>
                    </Show>
                </div>
            </form>
        </section>
    }
}

#[component]
fn FieldInput(
    input: Input,
    error: RwSignal<Option<api::Error>>,
    /// where the server reports its error, like `settings.calendars.1.url`
    path: String,
) -> impl IntoView {
    let i18n = use_i18n();
    let Input {
        field,
        value,
        clear,
        secret_set,
        rows,
    } = input.clone();
    let required = field.required;
    let clearable = matches!(field.kind, FieldKind::Secret) && secret_set && !required;
    let control = match field.kind {
        FieldKind::Records { fields } => {
            return view! { <RecordsInput label=field.label rows fields error path /> }.into_any();
        }
        FieldKind::Text => {
            view! { <input type="text" required=required bind:value=value /> }.into_any()
        }
        FieldKind::Url => view! {
            <input
                type="url"
                inputmode="url"
                autocapitalize="none"
                spellcheck="false"
                required=required
                bind:value=value
            />
        }
        .into_any(),
        FieldKind::Integer { min, max } => view! {
            <input
                type="number"
                inputmode="numeric"
                min=min
                max=max
                required=required
                bind:value=value
            />
        }
        .into_any(),
        FieldKind::Select { options } => view! {
            <select required=required bind:value=value>
                <option value="" selected=value.get_untracked().is_empty()></option>
                {options
                    .into_iter()
                    .map(|option| {
                        let selected = value.get_untracked() == option;
                        let label = option.clone();
                        view! {
                            <option value=option selected=selected>
                                {label}
                            </option>
                        }
                    })
                    .collect_view()}
            </select>
        }
        .into_any(),
        FieldKind::List => view! {
            <textarea rows="4" required=required bind:value=value></textarea>
            <span class="hint">{move || i18n.t("pane-list-hint")}</span>
        }
        .into_any(),
        FieldKind::Secret => view! {
            <input
                type="password"
                autocomplete="new-password"
                // a set secret stays when the field is left empty
                required=required && !secret_set
                placeholder=move || {
                    if secret_set { i18n.t("pane-secret-set") } else { String::new() }
                }
                bind:value=value
            />
            <span class="hint">
                {move || {
                    if secret_set {
                        i18n.t("pane-secret-keep")
                    } else {
                        i18n.t("pane-secret-unset")
                    }
                }}
            </span>
        }
        .into_any(),
    };
    view! {
        <label>{field.label.clone()} {control} <ServerFieldError error field=path /></label>
        <Show when=move || clearable>
            <label class="check">
                <input type="checkbox" bind:checked=clear />
                {move || i18n.t("pane-secret-clear")}
            </label>
        </Show>
    }
    .into_any()
}

/// one fieldset per entry, to add, remove and reorder
#[component]
fn RecordsInput(
    label: String,
    rows: RwSignal<Vec<Row>>,
    fields: Vec<FieldInfo>,
    error: RwSignal<Option<api::Error>>,
    path: String,
) -> impl IntoView {
    let i18n = use_i18n();
    let fields = StoredValue::new(fields);
    let path = StoredValue::new(path);
    let swap = move |index: usize| rows.update(|rows| rows.swap(index, index + 1));
    let entries = move || {
        let current = rows.get();
        let count = current.len();
        current
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let key = row.key;
                let (first, last) = (index == 0, index + 1 >= count);
                let number = (index + 1).to_string();
                view! {
                    <fieldset class="record">
                        <legend>{number}</legend>
                        {row
                            .inputs
                            .into_iter()
                            .map(|input| {
                                let path = format!(
                                    "{}.{index}.{}",
                                    path.get_value(),
                                    input.field.key,
                                );
                                view! { <FieldInput input error path /> }
                            })
                            .collect_view()}
                        <div class="actions">
                            <button
                                type="button"
                                aria-label=move || i18n.t("move-up")
                                title=move || i18n.t("move-up")
                                disabled=first
                                on:click=move |_| swap(index - 1)
                            >
                                "↑"
                            </button>
                            <button
                                type="button"
                                aria-label=move || i18n.t("move-down")
                                title=move || i18n.t("move-down")
                                disabled=last
                                on:click=move |_| swap(index)
                            >
                                "↓"
                            </button>
                            <button
                                type="button"
                                class="danger"
                                on:click=move |_| rows.update(|rows| rows.retain(|r| r.key != key))
                            >
                                {move || i18n.t("pane-record-remove")}
                            </button>
                        </div>
                    </fieldset>
                }
            })
            .collect_view()
    };
    view! {
        <div class="records">
            <span class="label">{label}</span>
            {entries}
            <ServerFieldError error field=path.get_value() />
            <button
                type="button"
                on:click=move |_| {
                    rows.update(|rows| rows.push(Row::new(&fields.get_value(), None)))
                }
            >
                {move || i18n.t("pane-record-add")}
            </button>
        </div>
    }
}
