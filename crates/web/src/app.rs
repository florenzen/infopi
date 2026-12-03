use infokiosk_protocol::Language;
use leptos::prelude::*;
use leptos_router::components::{A, Route, Router, Routes};
use leptos_router::path;

use crate::api;
use crate::auth::{self, use_auth};
use crate::errors::ErrorText;
use crate::i18n::{self, LANGUAGES, use_i18n};
use crate::login::Login;
use crate::password::ChangePassword;
use crate::users::Users;

#[component]
pub fn App() -> impl IntoView {
    i18n::provide();
    auth::provide();
    let i18n = use_i18n();
    // screen readers and hyphenation follow the page's language
    Effect::new(move || {
        if let Some(root) = document().document_element() {
            let _ = root.set_attribute("lang", i18n::code(i18n.language.get()));
        }
    });

    view! {
        <Router>
            <Shell />
        </Router>
    }
}

/// everything that needs the router
#[component]
fn Shell() -> impl IntoView {
    let i18n = use_i18n();
    auth::guard();
    let allowed = auth::page_allowed();
    view! {
        <Header />
        <main>
            <Show
                when=move || allowed.get()
                fallback=move || view! { <p class="muted">{move || i18n.t("status-loading")}</p> }
            >
                <Routes fallback=NotFound>
                    <Route path=path!("/") view=Home />
                    <Route path=path!("/login") view=Login />
                    <Route path=path!("/password") view=ChangePassword />
                    <Route path=path!("/users") view=Users />
                </Routes>
            </Show>
        </main>
    }
}

#[component]
fn Header() -> impl IntoView {
    let i18n = use_i18n();
    let auth = use_auth();
    // all pages but the password page are locked until a required change is done
    let navigation = move || auth.session().filter(|info| !info.must_change).is_some();
    view! {
        <header>
            <A href="/" attr:class="brand">
                <strong>{move || i18n.t("app-title")}</strong>
                <span>{move || i18n.t("app-subtitle")}</span>
            </A>
            <nav class="languages" aria-label=move || i18n.t("language")>
                {LANGUAGES
                    .map(|language| {
                        view! { <LanguageButton language /> }
                    })}
            </nav>
            <Show when=move || auth.session().is_some()>
                <nav class="main" aria-label=move || i18n.t("nav-label")>
                    <Show when=navigation>
                        <A href="/">{move || i18n.t("nav-home")}</A>
                        <A href="/users">{move || i18n.t("nav-users")}</A>
                        <A href="/password">{move || i18n.t("nav-password")}</A>
                    </Show>
                    <span class="user muted">
                        {move || auth.session().map(|info| info.username)}
                    </span>
                    <button on:click=move |_| auth.logout()>{move || i18n.t("nav-logout")}</button>
                </nav>
            </Show>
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
    let auth = use_auth();
    let info = LocalResource::new(move || async move { auth.check(api::server_info().await) });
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
fn NotFound() -> impl IntoView {
    let i18n = use_i18n();
    view! {
        <section class="card">
            <h1>{move || i18n.t("not-found-title")}</h1>
            <A href="/">{move || i18n.t("not-found-back")}</A>
        </section>
    }
}
