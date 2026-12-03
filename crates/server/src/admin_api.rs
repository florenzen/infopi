use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use axum::extract::{ConnectInfo, Path as UrlPath, Request, State};
use axum::http::header::{RETRY_AFTER, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use infokiosk_protocol::API_VERSION;
use infokiosk_protocol::admin::{
    ApiError, ErrorCode, FieldError, LoginRequest, NewUser, PasswordChange, ServerInfo,
    SessionInfo, UserSummary, paths,
};
use tokio::sync::Semaphore;

use crate::auth::{Clock, LoginLimiter, Session, SessionId, SessionStore, clear_cookie};
use crate::config::User;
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
}

impl AdminState {
    /// removes expired sessions
    pub fn open(data_dir: &Path, clock: Arc<dyn Clock>) -> std::io::Result<Self> {
        let sessions = SessionStore::open(data_dir)?;
        let left = sessions.purge(clock.now())?;
        tracing::info!(sessions = left, "admin sessions loaded");
        Ok(Self {
            users: UserStore::new(data_dir),
            sessions,
            limiter: Arc::default(),
            hashing: Arc::new(Semaphore::new(PARALLEL_HASHES)),
            clock,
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
        version: env!("CARGO_PKG_VERSION").to_owned(),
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
