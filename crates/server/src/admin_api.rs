// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use axum::extract::{ConnectInfo, FromRequestParts, Path as UrlPath, Request, State};
use axum::http::header::{ACCEPT_LANGUAGE, RETRY_AFTER, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use infokiosk_protocol::admin::{
    AdminConfig, ApiError, ErrorCode, FieldError, FieldInfo, FieldKind, GeneralSettings,
    LoginRequest, MovePage, MovePane, NewPane, NewUser, PageInput, PaneInput, PaneTypeInfo,
    PasswordChange, SearchResult, ServerInfo, SessionInfo, UserSummary, paths,
};
use infokiosk_protocol::{API_VERSION, Language};
use tokio::sync::Semaphore;

use crate::admin_config::{ConfigAccess, EditError};
use crate::auth::{Clock, LoginLimiter, Session, SessionId, SessionStore, clear_cookie};
use crate::config::User;
use crate::http::HttpClient;
use crate::locale;
use crate::pane;
use crate::users::{UserError, UserStore, verify_password};

/// at most this many password hashes at once, each takes 19 MiB and a CPU core for a while
const PARALLEL_HASHES: usize = 2;

#[derive(Clone)]
pub struct AdminState {
    users: UserStore,
    sessions: SessionStore,
    limiter: Arc<LoginLimiter>,
    hashing: Arc<Semaphore>,
    clock: Arc<dyn Clock>,
    config: Arc<ConfigAccess>,
    /// for search fields, which ask the pane type's source
    client: Arc<HttpClient>,
}

impl AdminState {
    /// removes expired sessions
    pub fn open(
        data_dir: &Path,
        clock: Arc<dyn Clock>,
        config: Arc<ConfigAccess>,
        client: Arc<HttpClient>,
    ) -> std::io::Result<Self> {
        let sessions = SessionStore::open(data_dir)?;
        let left = sessions.purge(clock.now())?;
        tracing::info!(sessions = left, "admin sessions loaded");
        Ok(Self {
            users: UserStore::new(data_dir),
            sessions,
            limiter: Arc::default(),
            hashing: Arc::new(Semaphore::new(PARALLEL_HASHES)),
            clock,
            config,
            client,
        })
    }

    /// runs slow password hashing off the async workers, a few at a time
    async fn hashing<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, Failure> {
        let _permit = self
            .hashing
            .acquire()
            .await
            .map_err(|_| Failure::internal())?;
        tokio::task::spawn_blocking(work)
            .await
            .map_err(|_| Failure::internal())
    }
}

/// the admin API; mounted under [`paths::PREFIX`] by [`crate::admin_app`]
pub fn router(state: AdminState) -> Router {
    let relative = |path: &'static str| &path[paths::PREFIX.len()..];
    let full = Router::new()
        .route(relative(paths::INFO), get(info))
        .route(relative(paths::PANE_TYPES), get(pane_types))
        .route(relative(paths::TIME_ZONES), get(time_zones))
        .route(
            &format!(
                "{}/{{pane_type}}/fields/{{field}}/search",
                relative(paths::PANE_TYPES)
            ),
            get(search),
        )
        .route(relative(paths::CONFIG), get(config))
        .route(relative(paths::GENERAL), put(set_general))
        .route(relative(paths::PAGES), post(add_page))
        .route(
            &format!("{}/{{id}}", relative(paths::PAGES)),
            put(update_page).delete(remove_page),
        )
        .route(
            &format!("{}/{{id}}/move", relative(paths::PAGES)),
            post(move_page),
        )
        .route(
            &format!("{}/{{id}}/panes", relative(paths::PAGES)),
            post(add_pane),
        )
        .route(
            &relative_owned(&paths::pane("{id}")),
            put(update_pane).delete(remove_pane),
        )
        .route(&relative_owned(&paths::pane_move("{id}")), post(move_pane))
        .route(relative(paths::USERS), get(list_users).post(add_user))
        .route(
            &format!("{}/{{name}}", relative(paths::USERS)),
            delete(remove_user),
        )
        .route_layer(middleware::from_fn(require_changed_password));
    let session = Router::new()
        .route(relative(paths::LOGOUT), post(logout))
        .route(relative(paths::PASSWORD), post(change_password))
        .merge(full)
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_session,
        ));
    Router::new()
        .route(relative(paths::LOGIN), post(login))
        .route(relative(paths::SESSION), get(session_info))
        .merge(session)
        // JSON for the frontend's API client instead of the app's index page
        .fallback(|| async { error(StatusCode::NOT_FOUND, ErrorCode::NotFound) })
        .with_state(state)
}

pub fn error(status: StatusCode, code: ErrorCode) -> Response {
    Failure::new(status, code).into_response()
}

#[derive(Debug)]
struct Failure {
    status: StatusCode,
    error: ApiError,
}

impl Failure {
    fn new(status: StatusCode, code: ErrorCode) -> Self {
        Self {
            status,
            error: ApiError::new(code),
        }
    }

    fn internal() -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::Internal)
    }

    fn field(field: &str, code: ErrorCode) -> Self {
        let mut failure = Self::new(StatusCode::UNPROCESSABLE_ENTITY, ErrorCode::Invalid);
        failure.error.fields.push(FieldError::new(field, code));
        failure
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let mut response = (self.status, Json(&self.error)).into_response();
        if let Some(seconds) = self.error.retry_after_seconds {
            response
                .headers_mut()
                .insert(RETRY_AFTER, HeaderValue::from(seconds));
        }
        if self.error.code == ErrorCode::Unauthorized {
            response.headers_mut().insert(SET_COOKIE, clear_cookie());
        }
        response
    }
}

/// logs the cause, the client only learns that something went wrong
fn internal(error: impl std::fmt::Display) -> Failure {
    tracing::error!(%error, "admin request failed");
    Failure::internal()
}

impl From<UserError> for Failure {
    fn from(error: UserError) -> Self {
        match error {
            UserError::Rejected(code) => match code {
                ErrorCode::NoSuchUser => Self::new(StatusCode::NOT_FOUND, code),
                ErrorCode::LastUser => Self::new(StatusCode::CONFLICT, code),
                ErrorCode::InvalidUserName | ErrorCode::UserExists => Self::field("name", code),
                _ => Self::field("password", code),
            },
            other => internal(other),
        }
    }
}

/// the logged-in user, put into the request by [`require_session`]
#[derive(Debug, Clone)]
struct CurrentUser {
    user: User,
    session_id: SessionId,
}

impl CurrentUser {
    fn info(&self) -> SessionInfo {
        SessionInfo {
            username: self.user.name.clone(),
            must_change: self.user.must_change,
        }
    }
}

/// The user of the request's session, if valid. Also extends a session in use (true if it
/// needs a new cookie). The user is read fresh, so a removed user or a new password set
/// elsewhere (the CLI, another session) ends the session.
fn authenticate(
    state: &AdminState,
    headers: &HeaderMap,
) -> Result<Option<(CurrentUser, bool)>, Failure> {
    let Some(id) = SessionId::from_headers(headers) else {
        return Ok(None);
    };
    let now = state.clock.now();
    let Some(mut session) = state.sessions.load(&id, now).map_err(internal)? else {
        return Ok(None);
    };
    let user = state.users.get(&session.user).map_err(internal)?;
    let Some(user) = user.filter(|user| session.belongs_to(user)) else {
        state.sessions.delete(&id).map_err(internal)?;
        return Ok(None);
    };
    let renew = session.needs_renewal(now);
    if renew {
        session = Session::new(&user, now).ok_or_else(Failure::internal)?;
        state.sessions.save(&id, &session).map_err(internal)?;
    }
    let current = CurrentUser {
        user,
        session_id: id,
    };
    Ok(Some((current, renew)))
}

async fn require_session(
    State(state): State<AdminState>,
    mut request: Request,
    next: Next,
) -> Result<Response, Failure> {
    let (current, renew) = authenticate(&state, request.headers())?
        .ok_or_else(|| Failure::new(StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized))?;
    let cookie = current.session_id.cookie();
    request.extensions_mut().insert(current);
    let mut response = next.run(request).await;
    if renew && !response.headers().contains_key(SET_COOKIE) {
        response.headers_mut().insert(SET_COOKIE, cookie);
    }
    Ok(response)
}

async fn require_changed_password(
    Extension(current): Extension<CurrentUser>,
    request: Request,
    next: Next,
) -> Response {
    if current.user.must_change {
        error(StatusCode::FORBIDDEN, ErrorCode::PasswordChangeRequired)
    } else {
        next.run(request).await
    }
}

async fn login(
    State(state): State<AdminState>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    Json(request): Json<LoginRequest>,
) -> Result<Response, Failure> {
    let client = client.ip();
    if let Err(wait) = state.limiter.begin(client, state.clock.now()) {
        tracing::warn!(%client, "login rate limit reached");
        let mut failure = Failure::new(StatusCode::TOO_MANY_REQUESTS, ErrorCode::RateLimited);
        failure.error.retry_after_seconds = Some(wait.as_secs());
        return Err(failure);
    }
    let user = state.users.get(&request.username).map_err(internal)?;
    let (user, valid) = state
        .hashing(move || {
            let valid = verify_password(user.as_ref(), &request.password);
            (user, valid)
        })
        .await?;
    let Some(user) = user.filter(|_| valid) else {
        tracing::info!(%client, "failed login");
        return Err(Failure::new(
            StatusCode::UNAUTHORIZED,
            ErrorCode::WrongCredentials,
        ));
    };
    state.limiter.succeeded(client);
    let session = Session::new(&user, state.clock.now()).ok_or_else(Failure::internal)?;
    let id = state.sessions.create(&session).map_err(internal)?;
    tracing::info!(user = %user.name, %client, "login");
    let current = CurrentUser {
        user,
        session_id: id.clone(),
    };
    Ok(([(SET_COOKIE, id.cookie())], Json(current.info())).into_response())
}

async fn logout(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Response, Failure> {
    state
        .sessions
        .delete(&current.session_id)
        .map_err(internal)?;
    Ok(([(SET_COOKIE, clear_cookie())], StatusCode::NO_CONTENT).into_response())
}

/// `null` without a valid session instead of 401, which browsers would log as an error on every visit of the login page
async fn session_info(
    State(state): State<AdminState>,
    headers: HeaderMap,
) -> Result<Response, Failure> {
    Ok(match authenticate(&state, &headers)? {
        Some((current, renew)) => {
            let mut response = Json(Some(current.info())).into_response();
            if renew {
                response
                    .headers_mut()
                    .insert(SET_COOKIE, current.session_id.cookie());
            }
            response
        }
        None if SessionId::from_headers(&headers).is_some() => {
            ([(SET_COOKIE, clear_cookie())], Json(None::<SessionInfo>)).into_response()
        }
        None => Json(None::<SessionInfo>).into_response(),
    })
}

/// ends the user's other sessions; this one continues with the new password
async fn change_password(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
    Json(change): Json<PasswordChange>,
) -> Result<Json<SessionInfo>, Failure> {
    if change.new == change.current {
        return Err(Failure::field("new", ErrorCode::PasswordUnchanged));
    }
    let users = state.users.clone();
    let user = current.user.clone();
    let updated = state
        .hashing(move || {
            if !verify_password(Some(&user), &change.current) {
                return Err(Failure::field("current", ErrorCode::WrongPassword));
            }
            users
                .set_password(&user.name, &change.new, false)
                .map_err(|error| match error {
                    UserError::Rejected(code) => Failure::field("new", code),
                    other => internal(other),
                })
        })
        .await??;
    let session = Session::new(&updated, state.clock.now()).ok_or_else(Failure::internal)?;
    state
        .sessions
        .save(&current.session_id, &session)
        .map_err(internal)?;
    tracing::info!(user = %updated.name, "password changed");
    Ok(Json(
        CurrentUser {
            user: updated,
            session_id: current.session_id,
        }
        .info(),
    ))
}

async fn info() -> Json<ServerInfo> {
    Json(ServerInfo {
        version: infokiosk_protocol::VERSION.to_owned(),
        display_api_version: API_VERSION,
    })
}

async fn list_users(State(state): State<AdminState>) -> Result<Json<Vec<UserSummary>>, Failure> {
    let users = state.users.load().map_err(internal)?;
    Ok(Json(
        users
            .users
            .into_iter()
            .map(|user| UserSummary {
                name: user.name,
                must_change: user.must_change,
            })
            .collect(),
    ))
}

async fn add_user(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
    Json(new): Json<NewUser>,
) -> Result<(StatusCode, Json<UserSummary>), Failure> {
    let users = state.users.clone();
    let name = new.name.clone();
    state
        .hashing(move || users.add(&new.name, &new.password, true))
        .await??;
    tracing::info!(user = %name, by = %current.user.name, "user added");
    Ok((
        StatusCode::CREATED,
        Json(UserSummary {
            name,
            must_change: true,
        }),
    ))
}

async fn remove_user(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
    UrlPath(name): UrlPath<String>,
) -> Result<StatusCode, Failure> {
    state.users.remove(&name)?;
    tracing::info!(user = %name, by = %current.user.name, "user removed");
    Ok(StatusCode::NO_CONTENT)
}

fn relative_owned(path: &str) -> String {
    path[paths::PREFIX.len()..].to_owned()
}

/// the language for texts in answers, as the frontend sends it; German if unknown
struct RequestLanguage(Language);

impl<S: Send + Sync> FromRequestParts<S> for RequestLanguage {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let first = parts
            .headers
            .get(ACCEPT_LANGUAGE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(',').next())
            .map(|tag| tag.trim().to_ascii_lowercase());
        let language = match first.as_deref() {
            Some(tag) if tag == "en" || tag.starts_with("en-") => Language::En,
            _ => Language::De,
        };
        Ok(Self(language))
    }
}

fn edit_failure(error: EditError, language: Language) -> Failure {
    match error {
        EditError::NoSuchPage => Failure::new(StatusCode::NOT_FOUND, ErrorCode::NoSuchPage),
        EditError::NoSuchPane => Failure::new(StatusCode::NOT_FOUND, ErrorCode::NoSuchPane),
        EditError::PageNotEmpty => Failure::new(StatusCode::CONFLICT, ErrorCode::PageNotEmpty),
        EditError::Invalid(errors) => {
            let mut failure = Failure::new(StatusCode::UNPROCESSABLE_ENTITY, ErrorCode::Invalid);
            failure.error.fields = errors
                .into_iter()
                .map(|(field, message)| FieldError {
                    field,
                    code: ErrorCode::Invalid,
                    message: message.text(language),
                })
                .collect();
            failure
        }
        EditError::Storage(error) => internal(error),
    }
}

type ConfigResult = Result<Json<AdminConfig>, Failure>;

/// logs who changed what, then answers with the whole config
fn changed(
    result: Result<AdminConfig, EditError>,
    current: &CurrentUser,
    what: &str,
    language: Language,
) -> ConfigResult {
    let config = result.map_err(|error| edit_failure(error, language))?;
    tracing::info!(by = %current.user.name, what, "config changed");
    Ok(Json(config))
}

async fn config(State(state): State<AdminState>) -> Json<AdminConfig> {
    Json(state.config.config())
}

async fn set_general(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
    RequestLanguage(language): RequestLanguage,
    Json(general): Json<GeneralSettings>,
) -> ConfigResult {
    changed(
        state.config.set_general(general),
        &current,
        "general settings",
        language,
    )
}

async fn add_page(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
    RequestLanguage(language): RequestLanguage,
    Json(input): Json<PageInput>,
) -> ConfigResult {
    changed(
        state.config.add_page(input),
        &current,
        "page added",
        language,
    )
}

async fn update_page(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
    RequestLanguage(language): RequestLanguage,
    UrlPath(id): UrlPath<String>,
    Json(input): Json<PageInput>,
) -> ConfigResult {
    changed(
        state.config.update_page(&id, input),
        &current,
        "page changed",
        language,
    )
}

async fn remove_page(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
    RequestLanguage(language): RequestLanguage,
    UrlPath(id): UrlPath<String>,
) -> ConfigResult {
    changed(
        state.config.remove_page(&id),
        &current,
        "page removed",
        language,
    )
}

async fn move_page(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
    RequestLanguage(language): RequestLanguage,
    UrlPath(id): UrlPath<String>,
    Json(target): Json<MovePage>,
) -> ConfigResult {
    changed(
        state.config.move_page(&id, target.index),
        &current,
        "page moved",
        language,
    )
}

async fn add_pane(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
    RequestLanguage(language): RequestLanguage,
    UrlPath(page): UrlPath<String>,
    Json(new): Json<NewPane>,
) -> ConfigResult {
    changed(
        state.config.add_pane(&page, new),
        &current,
        "pane added",
        language,
    )
}

async fn update_pane(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
    RequestLanguage(language): RequestLanguage,
    UrlPath(id): UrlPath<String>,
    Json(input): Json<PaneInput>,
) -> ConfigResult {
    changed(
        state.config.update_pane(&id, input),
        &current,
        "pane changed",
        language,
    )
}

async fn remove_pane(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
    RequestLanguage(language): RequestLanguage,
    UrlPath(id): UrlPath<String>,
) -> ConfigResult {
    changed(
        state.config.remove_pane(&id),
        &current,
        "pane removed",
        language,
    )
}

async fn move_pane(
    State(state): State<AdminState>,
    Extension(current): Extension<CurrentUser>,
    RequestLanguage(language): RequestLanguage,
    UrlPath(id): UrlPath<String>,
    Json(target): Json<MovePane>,
) -> ConfigResult {
    changed(
        state.config.move_pane(&id, target),
        &current,
        "pane moved",
        language,
    )
}

async fn pane_types(RequestLanguage(language): RequestLanguage) -> Json<Vec<PaneTypeInfo>> {
    let text = |key: &str| locale::text(language, key, None);
    Json(
        pane::PANE_TYPES
            .iter()
            .map(|pane_type| PaneTypeInfo {
                id: pane_type.id().to_owned(),
                name: text(pane_type.name()),
                fields: field_infos(pane_type.fields(), &text),
            })
            .collect(),
    )
}

fn field_infos(fields: &[pane::Field], text: &impl Fn(&str) -> String) -> Vec<FieldInfo> {
    fields
        .iter()
        .map(|field| FieldInfo {
            key: field.key.to_owned(),
            label: text(field.label),
            kind: match field.kind {
                pane::FieldKind::Text => FieldKind::Text,
                pane::FieldKind::Url => FieldKind::Url,
                pane::FieldKind::Integer { min, max } => FieldKind::Integer { min, max },
                pane::FieldKind::Select(options) => FieldKind::Select {
                    options: options.iter().map(|&o| o.to_owned()).collect(),
                },
                pane::FieldKind::List => FieldKind::List,
                pane::FieldKind::Secret => FieldKind::Secret,
                pane::FieldKind::Records(fields) => FieldKind::Records {
                    fields: field_infos(fields, text),
                },
                pane::FieldKind::Search => FieldKind::Search,
            },
            required: field.required,
        })
        .collect()
}

#[derive(serde::Deserialize)]
struct SearchQuery {
    q: String,
}

/// at most this long, a search text is a name, not a document
const MAX_SEARCH_LENGTH: usize = 100;

async fn search(
    State(state): State<AdminState>,
    UrlPath((pane_type, field)): UrlPath<(String, String)>,
    axum::extract::Query(query): axum::extract::Query<SearchQuery>,
) -> Result<Json<Vec<SearchResult>>, Failure> {
    let pane_type = pane::find(&pane_type)
        .filter(|t| {
            t.fields()
                .iter()
                .any(|f| f.key == field && f.kind == pane::FieldKind::Search)
        })
        .ok_or_else(|| Failure::new(StatusCode::NOT_FOUND, ErrorCode::NotFound))?;
    if query.q.chars().count() > MAX_SEARCH_LENGTH {
        return Err(Failure::field("q", ErrorCode::Invalid));
    }
    pane_type
        .search(&field, &query.q, &state.client)
        .await
        .map(Json)
        .map_err(|error| {
            tracing::warn!(pane_type = pane_type.id(), %error, "search failed");
            Failure::new(StatusCode::BAD_GATEWAY, ErrorCode::SearchFailed)
        })
}

/// IANA names known to the system's time zone database, sorted
async fn time_zones() -> Json<Vec<String>> {
    let mut names: Vec<String> = jiff::tz::db()
        .available()
        .map(|name| name.as_str().to_owned())
        .collect();
    names.sort();
    Json(names)
}
