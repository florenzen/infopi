use infokiosk_protocol::Language;
use leptos::prelude::*;
use leptos_router::components::{A, Route, Router, Routes};
use leptos_router::path;

use crate::api;
use crate::i18n::{self, LANGUAGES, use_i18n};

#[component]
pub fn App() -> impl IntoView {
    i18n::provide();
    let i18n = use_i18n();
    // screen readers and hyphenation follow the page's language
    Effect::new(move || {
        if let Some(root) = document().document_element() {
            let _ = root.set_attribute("lang", i18n::code(i18n.language.get()));
        }
    });

    view! {
        <Router>
            <Header />
            <main>
                <Routes fallback=NotFound>
                    <Route path=path!("/") view=Home />
                </Routes>
            </main>
        </Router>
    }
}

#[component]
fn Header() -> impl IntoView {
    let i18n = use_i18n();
    view! {
        <header>
            <A href="/" attr:class="brand">
                <strong>{move || i18n.t("app-title")}</strong>
                <span>{move || i18n.t("app-subtitle")}</span>
            </A>
            <nav aria-label=move || {
                i18n.t("language")
            }>
                {LANGUAGES
                    .map(|language| {
                        view! { <LanguageButton language /> }
                    })}
            </nav>
        </header>
    }
}

#[component]
fn LanguageButton(language: Language) -> impl IntoView {
    let i18n = use_i18n();
    view! {
        <button
            aria-pressed=move || (i18n.language.get() == language).to_string()
            on:click=move |_| i18n.set(language)
        >
            {i18n::code(language).to_uppercase()}
        </button>
    }
}

#[component]
fn Home() -> impl IntoView {
    let i18n = use_i18n();
    let info = LocalResource::new(api::server_info);
    view! {
        <section class="card">
            <h1>{move || i18n.t("home-server")}</h1>
            <Suspense fallback=move || {
                view! { <p class="muted">{move || i18n.t("status-loading")}</p> }
            }>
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
            </Suspense>
        </section>
    }
}

#[component]
fn ErrorText(error: api::Error) -> impl IntoView {
    let i18n = use_i18n();
    let text = move || match &error {
        api::Error::Network => i18n.t("error-network"),
        api::Error::Api(error) => error.message.clone(),
    };
    view! {
        <p class="error" role="alert">
            {text}
        </p>
    }
}

#[component]
fn NotFound() -> impl IntoView {
    let i18n = use_i18n();
    view! {
        <section class="card">
            <h1>{move || i18n.t("not-found-title")}</h1>
            <A href="/">{move || i18n.t("not-found-back")}</A>
        </section>
    }
}
