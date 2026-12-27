//! Server-rendered administration with database sessions and session-bound CSRF.
pub(crate) mod database;
use crate::{HttpError, HttpResult, boundary, routers::Routes};
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
};
use bytes::Bytes;
use chrono::{DateTime, Datelike, Duration, Utc};
use hmac::{Hmac, Mac};
use minijinja::Environment;
use scrapper_core::{
    Error, ErrorKind,
    configuration::{ValidatedConfiguration, default_configuration},
    contracts::decode_json_value,
    control::*,
    security::{self, LOGIN_CSRF_COOKIE, SESSION_COOKIE},
};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
    time::{Duration as StdDuration, Instant},
};
use uuid::Uuid;

#[path = "photos.rs"]
mod photos;
#[derive(Clone)]
pub struct WebState {
    pub photos: Arc<dyn scrapper_core::photo_catalog::PhotoCatalog>,
    pub sessions: Arc<dyn AdminSessions>,
    pub profiles: Arc<dyn Profiles>,
    pub configurations: Arc<dyn Configurations>,
    pub agents: Arc<dyn AgentAdministration>,
    pub archives: Arc<dyn Archives>,
    pub administration: Arc<dyn Administration>,
    pub jobs: Arc<dyn JobAdministration>,
    pub templates: Arc<Environment<'static>>,
    pub username: String,
    pub password: Arc<String>,
    pub session_secret: Arc<Vec<u8>>,
    pub session_hours: i64,
    pub remember_days: i64,
    pub max_json_bytes: usize,
    pub private_origin: String,
    pub public_origin: Option<String>,
    pub(crate) login_limiter: Arc<LoginLimiter>,
}

#[derive(Debug)]
pub(crate) struct LoginLimiter {
    state: Mutex<LoginLimitState>,
    attempt_limit: u32,
    window: StdDuration,
    block: StdDuration,
}
#[derive(Debug, Default)]
struct LoginLimitState {
    window_started: Option<Instant>,
    attempts: u32,
    blocked_until: Option<Instant>,
}
#[derive(Clone, Copy, Debug)]
struct LoginPermit {
    reaches_limit: bool,
}
#[derive(Clone, Copy, Debug)]
enum LoginAdmission {
    Allowed(LoginPermit),
    Blocked {
        retry_after: StdDuration,
        newly_blocked: bool,
    },
}
impl LoginLimiter {
    /// The service has one configured administrator. One process-wide bucket prevents
    /// username/address rotation and keeps attacker-controlled state at constant size.
    pub(crate) fn new(
        attempt_limit: u32,
        window: StdDuration,
        block: StdDuration,
    ) -> Result<Self, Error> {
        if attempt_limit < 2 || window.is_zero() || block.is_zero() {
            return Err(Error::invalid("The administration login limit is invalid."));
        }
        Ok(Self {
            state: Mutex::new(LoginLimitState::default()),
            attempt_limit,
            window,
            block,
        })
    }
    fn state(&self) -> Result<std::sync::MutexGuard<'_, LoginLimitState>, Error> {
        self.state
            .lock()
            .map_err(|_| Error::internal("The administration login limit is unavailable."))
    }
    fn admit(&self, now: Instant) -> Result<LoginAdmission, Error> {
        let mut state = self.state()?;
        if let Some(until) = state.blocked_until {
            if until > now {
                return Ok(LoginAdmission::Blocked {
                    retry_after: until.duration_since(now),
                    newly_blocked: false,
                });
            }
            *state = LoginLimitState::default();
        }
        if state
            .window_started
            .is_none_or(|started| now.saturating_duration_since(started) >= self.window)
        {
            state.window_started = Some(now);
            state.attempts = 0;
        }
        if state.attempts >= self.attempt_limit {
            let until = now
                .checked_add(self.block)
                .ok_or_else(|| Error::internal("The administration login limit overflowed."))?;
            state.attempts = 0;
            state.blocked_until = Some(until);
            return Ok(LoginAdmission::Blocked {
                retry_after: self.block,
                newly_blocked: true,
            });
        }
        state.attempts += 1;
        Ok(LoginAdmission::Allowed(LoginPermit {
            reaches_limit: state.attempts == self.attempt_limit,
        }))
    }
    fn failed(&self, permit: LoginPermit, now: Instant) -> Result<Option<StdDuration>, Error> {
        if !permit.reaches_limit {
            return Ok(None);
        }
        let mut state = self.state()?;
        if state.attempts < self.attempt_limit
            || state.blocked_until.is_some_and(|until| until > now)
        {
            return Ok(None);
        }
        let until = now
            .checked_add(self.block)
            .ok_or_else(|| Error::internal("The administration login limit overflowed."))?;
        state.attempts = 0;
        state.blocked_until = Some(until);
        Ok(Some(self.block))
    }
    fn succeeded(&self) -> Result<(), Error> {
        *self.state()? = LoginLimitState::default();
        Ok(())
    }
}
pub fn router(state: WebState) -> Router {
    routes().with_state(state)
}
/// The present server-rendered pages, each a named handler.
pub(crate) fn routes() -> Routes<WebState> {
    let routes = Routes::new()
        .get("/login", login_page)
        .post("/login", login)
        .post("/logout", logout)
        .get("/", dashboard)
        .get("/profiles", profiles)
        .post("/profiles", profile_create)
        .post("/profiles/delete/confirm", profile_delete_confirmation)
        .post("/profiles/delete", profile_delete)
        .post("/profiles/{profile_id}/settings", profile_settings)
        .post("/profiles/{profile_id}/archive", profile_archive)
        .get("/configuration", configuration)
        .post("/configuration", configuration_create)
        .post(
            "/configuration/{revision_id}/activate",
            configuration_activate,
        )
        .get("/clients", clients)
        .post("/clients/enrollment", enrollment)
        .post("/clients/{agent_id}/revoke", agent_revoke)
        .get("/storage", storage)
        .post("/storage", storage_register)
        .get("/jobs", jobs)
        .post("/jobs/queue-cancel/confirm", queue_cancel_confirmation)
        .post("/jobs/queue-cancel", queue_cancel)
        .post("/jobs/{job_id}/cancel", job_cancel)
        .get("/audit", audit)
        .get("/static/style.css", style)
        .get("/static/app.js", script);

    routes.get("/photos", photos::page)
}
pub fn templates() -> scrapper_core::Result<Environment<'static>> {
    let mut env = Environment::new();
    env.add_global("product", scrapper_core::PRODUCT_NAME);
    for (name, source) in [
        ("base.html", include_str!("../templates/base.html")),
        ("login.html", include_str!("../templates/login.html")),
        (
            "dashboard.html",
            include_str!("../templates/dashboard.html"),
        ),
        ("profiles.html", include_str!("../templates/profiles.html")),
        (
            "profile_delete.html",
            include_str!("../templates/profile_delete.html"),
        ),
        (
            "configuration.html",
            include_str!("../templates/configuration.html"),
        ),
        ("clients.html", include_str!("../templates/clients.html")),
        (
            "enrollment.html",
            include_str!("../templates/enrollment.html"),
        ),
        ("storage.html", include_str!("../templates/storage.html")),
        ("jobs.html", include_str!("../templates/jobs.html")),
        (
            "queue_cancel.html",
            include_str!("../templates/queue_cancel.html"),
        ),
        ("photos.html", include_str!("../templates/photos.html")),
        ("audit.html", include_str!("../templates/audit.html")),
    ] {
        env.add_template(name, source)
            .map_err(|_| Error::internal("An administration template is invalid."))?;
    }
    Ok(env)
}
struct Admin {
    username: String,
    token: String,
    csrf: String,
    /// The caller asked for the facts of the page, not for the page.
    data: bool,
}
fn invalid() -> HttpError {
    Error::invalid("Form validation failed.").into()
}
fn forbidden() -> HttpError {
    HttpError::protocol(
        StatusCode::FORBIDDEN,
        "invalid_csrf",
        "The form expired or its origin is invalid. Reload the page.",
    )
}
pub(crate) fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let mut found = None;
    for value in headers.get_all(header::COOKIE) {
        for part in value.to_str().ok()?.split(';') {
            let (k, v) = part.trim().split_once('=')?;
            if k == name {
                if found.is_some() || v.is_empty() || v.len() > 512 || !v.is_ascii() {
                    return None;
                }
                found = Some(v.to_owned());
            }
        }
    }
    found
}
pub(crate) fn repository_session_token(
    session_secret: &[u8],
    username: &str,
    password: &str,
    browser_token: &str,
) -> HttpResult<String> {
    // The browser keeps only its random cookie. The repository receives a separate HMAC
    // identity whose generation changes with every configured credential rotation.
    let username_length = u64::try_from(username.len())
        .map_err(|_| Error::internal("The administration identity length is invalid."))?;
    let password_length = u64::try_from(password.len())
        .map_err(|_| Error::internal("The administration credential length is invalid."))?;
    let mut mac = Hmac::<Sha256>::new_from_slice(session_secret)
        .map_err(|_| Error::internal("The administration session key is invalid."))?;
    mac.update(b"admin-session-repository-token-v1\0");
    mac.update(&username_length.to_be_bytes());
    mac.update(username.as_bytes());
    mac.update(&password_length.to_be_bytes());
    mac.update(password.as_bytes());
    mac.update(browser_token.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}
async fn admin(s: &WebState, h: &HeaderMap) -> HttpResult<Admin> {
    let token = cookie(h, SESSION_COOKIE).ok_or_else(HttpError::redirect_login)?;
    let repository_token =
        repository_session_token(&s.session_secret, &s.username, &s.password, &token)?;
    let session = current_admin_session(s.sessions.as_ref(), &s.username, &repository_token)
        .await?
        .ok_or_else(HttpError::redirect_login)?;
    let csrf = security::csrf_for_session(&s.session_secret, &token);
    Ok(Admin {
        username: session.username,
        token,
        csrf,
        data: boundary::wants_data(h),
    })
}
pub(crate) async fn current_admin_session(
    sessions: &dyn AdminSessions,
    configured_username: &str,
    token: &str,
) -> HttpResult<Option<AdminSession>> {
    let Some(session) = sessions.admin_session(token).await? else {
        return Ok(None);
    };
    // Defense in depth: a repository token must never authenticate a row for another identity.
    // Credential rotation itself is enforced by repository_session_token's credential binding.
    if !security::constant_time_text(&session.username, configured_username) {
        sessions.revoke_admin_session(token).await?;
        return Ok(None);
    }
    Ok(Some(session))
}
fn csrf(s: &WebState, a: &Admin, h: &HeaderMap, f: &Form) -> HttpResult<()> {
    check_origin(s, h)?;
    if !security::constant_time_text(f.required("csrf_token", 512)?, &a.csrf) {
        return Err(forbidden());
    }
    Ok(())
}
fn check_origin(s: &WebState, h: &HeaderMap) -> HttpResult<()> {
    same_origin(&s.private_origin, s.public_origin.as_deref(), h)
}
pub(crate) fn same_origin(private: &str, public: Option<&str>, h: &HeaderMap) -> HttpResult<()> {
    if let Some(origin) = h.get(header::ORIGIN) {
        let text = origin.to_str().map_err(|_| forbidden())?;
        if text != private && public != Some(text) {
            return Err(forbidden());
        }
    } else if let Some(referer) = h.get(header::REFERER) {
        let url =
            url::Url::parse(referer.to_str().map_err(|_| forbidden())?).map_err(|_| forbidden())?;
        let origin = url.origin().ascii_serialization();
        if origin != private && public != Some(origin.as_str()) {
            return Err(forbidden());
        }
    }
    Ok(())
}
fn secure(s: &WebState, h: &HeaderMap) -> bool {
    s.public_origin
        .as_ref()
        .and_then(|u| url::Url::parse(u).ok())
        .is_some_and(|u| {
            u.scheme() == "https"
                && h.get(header::HOST)
                    .and_then(|h| h.to_str().ok())
                    .is_some_and(|h| boundary::authority(&u).is_ok_and(|authority| h == authority))
        })
}
fn set_cookie(
    response: &mut Response,
    name: &str,
    value: &str,
    path: &str,
    seconds: i64,
    secure: bool,
) -> HttpResult<()> {
    if !value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(Error::internal("Session cookie value is invalid.").into());
    }
    let text = format!(
        "{name}={value}; Path={path}; Max-Age={seconds}; HttpOnly; SameSite=Strict{}",
        if secure { "; Secure" } else { "" }
    );
    response.headers_mut().append(
        header::SET_COOKIE,
        text.parse()
            .map_err(|_| Error::internal("Session cookie could not be written."))?,
    );
    Ok(())
}
/// Convert JSON facts explicitly: arbitrary-precision Serde numbers have an internal
/// object representation which must never become an HTML field or form value.
fn template_value(value: &Value) -> minijinja::Value {
    match value {
        Value::Null => minijinja::Value::from(()),
        Value::Bool(value) => minijinja::Value::from(*value),
        Value::String(value) => minijinja::Value::from(value.clone()),
        Value::Array(values) => values.iter().map(template_value).collect(),
        Value::Object(values) => values
            .iter()
            .map(|(key, value)| (key.clone(), template_value(value)))
            .collect(),
        Value::Number(number) => {
            let raw = number.to_string();
            if raw.contains(['.', 'e', 'E']) {
                return number
                    .as_f64()
                    .map(minijinja::Value::from)
                    .unwrap_or_else(|| minijinja::Value::from(raw));
            }
            if let Some(value) = number.as_i128() {
                minijinja::Value::from(value)
            } else if let Some(value) = number.as_u128() {
                minijinja::Value::from(value)
            } else {
                minijinja::Value::from(raw)
            }
        }
    }
}
fn render(
    s: &WebState,
    name: &str,
    mut context: Value,
    a: Option<&Admin>,
    status: StatusCode,
) -> HttpResult<Response> {
    let object = context
        .as_object_mut()
        .ok_or_else(|| Error::internal("Page context is invalid."))?;
    if let Some(a) = a {
        object.insert("username".into(), json!(a.username));
        if a.data {
            return Ok((status, Json(context)).into_response());
        }
        object.insert("csrf".into(), json!(a.csrf));
    }
    let text = s
        .templates
        .get_template(name)
        .and_then(|t| t.render(template_value(&context)))
        .map_err(|_| Error::internal("The administration page could not be rendered."))?;
    Ok((status, Html(text)).into_response())
}
struct Form(BTreeMap<String, String>);
impl Form {
    fn required(&self, key: &str, max: usize) -> HttpResult<&str> {
        let v = self.0.get(key).ok_or_else(invalid)?;
        if v.is_empty() || v.len() > max {
            return Err(invalid());
        }
        Ok(v)
    }
    fn optional(&self, key: &str, max: usize) -> HttpResult<&str> {
        let v = self.0.get(key).map(String::as_str).unwrap_or("");
        if v.len() > max {
            return Err(invalid());
        }
        Ok(v)
    }
    fn number(&self, key: &str, min: i64, max: i64, default: Option<i64>) -> HttpResult<i64> {
        let value = match self.0.get(key) {
            Some(v) => v.parse().map_err(|_| invalid())?,
            None => default.ok_or_else(invalid)?,
        };
        if !(min..=max).contains(&value) {
            return Err(invalid());
        }
        Ok(value)
    }
    fn boolean(&self, key: &str) -> HttpResult<bool> {
        match self.0.get(key).map(String::as_str) {
            None | Some("false") | Some("0") => Ok(false),
            Some("true") | Some("1") | Some("on") => Ok(true),
            _ => Err(invalid()),
        }
    }
    fn json(&self, key: &str, default: Option<&str>) -> HttpResult<Value> {
        let text = match self.0.get(key) {
            Some(v) => v.as_str(),
            None => default.ok_or_else(invalid)?,
        };
        if text.len() > 262_144 {
            return Err(invalid());
        }
        let value = decode_json_value(text.as_bytes()).map_err(|_| invalid())?;
        if !value.is_object() {
            return Err(invalid());
        }
        Ok(value)
    }
}
async fn form_body(request: Request, max: usize) -> HttpResult<Bytes> {
    if request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .is_none_or(|v| v != "application/x-www-form-urlencoded")
    {
        return Err(invalid());
    }
    to_bytes(request.into_body(), max).await.map_err(|_| {
        HttpError::protocol(
            StatusCode::PAYLOAD_TOO_LARGE,
            "request_body_too_large",
            format!("Request body exceeds the configured limit of {max} bytes."),
        )
    })
}
async fn form(request: Request, max: usize, allowed: &[&str]) -> HttpResult<Form> {
    let bytes = form_body(request, max).await?;
    let mut map = BTreeMap::new();
    for (k, v) in url::form_urlencoded::parse(&bytes) {
        if !allowed.contains(&k.as_ref()) || map.insert(k.into_owned(), v.into_owned()).is_some() {
            return Err(invalid());
        }
    }
    Ok(Form(map))
}
fn retry_after_seconds(duration: StdDuration) -> u64 {
    duration
        .as_secs()
        .saturating_add(u64::from(duration.subsec_nanos() != 0))
        .max(1)
}
/// The screens that signing in can lead back to. Anything else leads to the overview, so
/// a link cannot send the owner to another place.
fn return_to(asked: Option<&str>) -> Option<&'static str> {
    ["/app", "/app/profiles", "/app/progress"]
        .into_iter()
        .find(|screen| asked == Some(*screen))
}
fn login_form(
    s: &WebState,
    headers: &HeaderMap,
    next: Option<&str>,
    error: Option<&str>,
    status: StatusCode,
    retry_after: Option<StdDuration>,
) -> HttpResult<Response> {
    let token = security::issue_login_csrf(&s.session_secret, Utc::now().timestamp());
    let mut response = render(
        s,
        "login.html",
        json!({
            "title":"Sign in",
            "error":error.unwrap_or_default(),
            "login_csrf":token,
            "next":next,
            "remember_days":s.remember_days
        }),
        None,
        status,
    )?;
    set_cookie(
        &mut response,
        LOGIN_CSRF_COOKIE,
        &token,
        "/login",
        900,
        secure(s, headers),
    )?;
    if let Some(retry_after) = retry_after {
        response.headers_mut().insert(
            header::RETRY_AFTER,
            retry_after_seconds(retry_after)
                .to_string()
                .parse()
                .map_err(|_| Error::internal("The login retry delay could not be written."))?,
        );
    }
    Ok(response)
}
fn login_rate_limited(
    s: &WebState,
    headers: &HeaderMap,
    next: Option<&str>,
    retry_after: StdDuration,
    newly_blocked: bool,
) -> HttpResult<Response> {
    if newly_blocked {
        tracing::warn!(
            code = "admin_login_rate_limited",
            retry_after_seconds = retry_after_seconds(retry_after),
            "Administration login attempts temporarily limited"
        );
    }
    login_form(
        s,
        headers,
        next,
        Some("Too many sign-in attempts. Try again later."),
        StatusCode::TOO_MANY_REQUESTS,
        Some(retry_after),
    )
}
async fn login_page(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let asked = url::form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes())
        .find(|(key, _)| key == "next")
        .map(|(_, value)| value.into_owned());
    let next = return_to(asked.as_deref());
    if let Some(token) = cookie(request.headers(), SESSION_COOKIE) {
        let repository_token =
            repository_session_token(&s.session_secret, &s.username, &s.password, &token)?;
        if current_admin_session(s.sessions.as_ref(), &s.username, &repository_token)
            .await?
            .is_some()
        {
            return Ok(Redirect::to(next.unwrap_or("/")).into_response());
        }
    }
    login_form(&s, request.headers(), next, None, StatusCode::OK, None)
}
async fn login(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let headers = request.headers().clone();
    check_origin(&s, &headers)?;
    let f = form(
        request,
        s.max_json_bytes,
        &["username", "password", "csrf_token", "remember_me", "next"],
    )
    .await?;
    let next = return_to(f.required("next", 32).ok());
    let token = f.required("csrf_token", 512)?;
    if !security::validate_login_csrf(
        &s.session_secret,
        token,
        &cookie(&headers, LOGIN_CSRF_COOKIE).unwrap_or_default(),
        Utc::now().timestamp(),
        900,
    ) {
        return Err(forbidden());
    }
    let username = f.required("username", 128)?;
    let password = f.required("password", 4096)?;
    let permit = match s.login_limiter.admit(Instant::now())? {
        LoginAdmission::Allowed(permit) => permit,
        LoginAdmission::Blocked {
            retry_after,
            newly_blocked,
        } => return login_rate_limited(&s, &headers, next, retry_after, newly_blocked),
    };
    let valid_username = security::constant_time_text(username, &s.username);
    let valid_password = security::constant_time_text(password, &s.password);
    let is_secure = secure(&s, &headers);
    if !(valid_username & valid_password) {
        if let Some(retry_after) = s.login_limiter.failed(permit, Instant::now())? {
            return login_rate_limited(&s, &headers, next, retry_after, true);
        }
        return login_form(
            &s,
            &headers,
            next,
            Some("Invalid credentials."),
            StatusCode::UNAUTHORIZED,
            None,
        );
    }
    let duration = if f.boolean("remember_me")? {
        Duration::days(s.remember_days)
    } else {
        Duration::hours(s.session_hours)
    };
    s.login_limiter.succeeded()?;
    let token = security::random_token(32);
    let repository_token =
        repository_session_token(&s.session_secret, &s.username, &s.password, &token)?;
    s.sessions
        .create_admin_session(username, &repository_token, Utc::now() + duration)
        .await?;
    let mut r = Redirect::to(next.unwrap_or("/")).into_response();
    set_cookie(
        &mut r,
        SESSION_COOKIE,
        &token,
        "/",
        duration.num_seconds(),
        is_secure,
    )?;
    set_cookie(&mut r, LOGIN_CSRF_COOKIE, "", "/login", 0, is_secure)?;
    Ok(r)
}
async fn logout(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(request, s.max_json_bytes, &["csrf_token"]).await?;
    csrf(&s, &a, &h, &f)?;
    let repository_token =
        repository_session_token(&s.session_secret, &s.username, &s.password, &a.token)?;
    s.sessions.revoke_admin_session(&repository_token).await?;
    let mut r = Redirect::to("/login").into_response();
    set_cookie(&mut r, SESSION_COOKIE, "", "/", 0, secure(&s, &h))?;
    Ok(r)
}
async fn dashboard(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    render(
        &s,
        "dashboard.html",
        json!({"title":"Overview","stats":s.administration.dashboard().await?,"refresh":true}),
        Some(&a),
        StatusCode::OK,
    )
}
async fn profiles(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    render(
        &s,
        "profiles.html",
        json!({"title":"Profiles","profiles":s.profiles.list_profiles().await?}),
        Some(&a),
        StatusCode::OK,
    )
}
async fn profile_create(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(
        request,
        s.max_json_bytes,
        &[
            "csrf_token",
            "username",
            "folder",
            "enabled",
            "selection_weight",
        ],
    )
    .await?;
    csrf(&s, &a, &h, &f)?;
    s.profiles
        .create_profile(
            NewProfile {
                username: f.required("username", 64)?,
                folder: f.required("folder", 255)?,
                enabled: f.boolean("enabled")?,
                selection_weight: f.number("selection_weight", 1, 1000, Some(1))?,
            },
            &a.username,
        )
        .await?;
    Ok(Redirect::to("/profiles").into_response())
}
async fn profile_settings(
    State(s): State<WebState>,
    Path(id): Path<i64>,
    request: Request,
) -> HttpResult<Response> {
    if id < 1 {
        return Err(invalid());
    }
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(
        request,
        s.max_json_bytes,
        &[
            "csrf_token",
            "username",
            "folder",
            "enabled",
            "display_order",
            "selection_weight",
            "row_version",
            "overrides_json",
        ],
    )
    .await?;
    csrf(&s, &a, &h, &f)?;
    let overrides = f.json("overrides_json", Some("{}"))?;
    s.profiles
        .update_profile_settings(
            id,
            ProfileSettings {
                username: f.required("username", 64)?,
                folder: f.required("folder", 255)?,
                enabled: f.boolean("enabled")?,
                display_order: f.number("display_order", 1, i64::MAX, None)?,
                selection_weight: f.number("selection_weight", 1, 1000, None)?,
                overrides: &overrides,
                row_version: f.number("row_version", 1, i64::MAX, None)?,
            },
            &a.username,
        )
        .await?;
    Ok(Redirect::to("/profiles").into_response())
}
async fn profile_archive(
    State(s): State<WebState>,
    Path(id): Path<i64>,
    request: Request,
) -> HttpResult<Response> {
    if id < 1 {
        return Err(invalid());
    }
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(request, s.max_json_bytes, &["csrf_token"]).await?;
    csrf(&s, &a, &h, &f)?;
    s.profiles.archive_profile(id, &a.username).await?;
    Ok(Redirect::to("/profiles").into_response())
}
fn profile_deletion_selection(f: &Form) -> HttpResult<Vec<ProfileSelection>> {
    // Typed struct decoding rejects duplicate/unknown keys and noninteger IDs;
    // retain the original bounded text until that strict decoding has completed.
    let selection: Vec<ProfileSelection> =
        serde_json::from_str(f.required("selection_json", 65_536)?).map_err(|_| invalid())?;
    validate_profile_selection(&selection)?;
    Ok(selection)
}
fn origin_bound_csrf(s: &WebState, a: &Admin, h: &HeaderMap, f: &Form) -> HttpResult<()> {
    let origins = h.get_all(header::ORIGIN).iter().count();
    let referers = h.get_all(header::REFERER).iter().count();
    if (origins == 0 && referers == 0) || origins > 1 || referers > 1 {
        return Err(forbidden());
    }
    csrf(s, a, h, f)
}
fn validate_deletion_plan(
    selection: &[ProfileSelection],
    plan: &ProfileDeletionPlan,
) -> HttpResult<()> {
    // The repository supplies names and blockers; submitted IDs/versions alone
    // are not evidence that a target is managed or safe to remove.
    let mut expected: Vec<_> = selection.iter().map(|p| (p.id, p.row_version)).collect();
    let mut actual: Vec<_> = plan
        .profiles
        .iter()
        .map(|p| (p.id, p.row_version))
        .collect();
    expected.sort_unstable();
    actual.sort_unstable();
    if actual != expected {
        return Err(Error::internal("The profile deletion plan is inconsistent.").into());
    }
    Ok(())
}
fn deletion_page(
    s: &WebState,
    a: &Admin,
    selection: &[ProfileSelection],
    plan: &ProfileDeletionPlan,
    completed: bool,
) -> HttpResult<Response> {
    validate_deletion_plan(selection, plan)?;
    let allowed = plan.can_delete();
    render(
        s,
        "profile_delete.html",
        json!({"title":if completed {"Profiles removed"} else if allowed {"Confirm profile deletion"} else {"Profile deletion blocked"},
            "profiles":plan.profiles,"count":selection.len(),"can_delete":allowed,"completed":completed,
            "selection_json":serde_json::to_string(selection).map_err(|_|invalid())?}),
        Some(a),
        if completed || allowed {
            StatusCode::OK
        } else {
            StatusCode::CONFLICT
        },
    )
}
async fn profile_delete_confirmation(
    State(s): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(request, s.max_json_bytes, &["csrf_token", "selection_json"]).await?;
    origin_bound_csrf(&s, &a, &h, &f)?;
    let selection = profile_deletion_selection(&f)?;
    let plan = s.profiles.plan_profile_deletion(&selection).await?;
    deletion_page(&s, &a, &selection, &plan, false)
}
async fn profile_delete(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(
        request,
        s.max_json_bytes,
        &["csrf_token", "selection_json", "confirm"],
    )
    .await?;
    origin_bound_csrf(&s, &a, &h, &f)?;
    if f.required("confirm", 32)? != "delete_profiles" {
        return Err(invalid());
    }
    let selection = profile_deletion_selection(&f)?;
    let plan = s.profiles.plan_profile_deletion(&selection).await?;
    validate_deletion_plan(&selection, &plan)?;
    if !plan.can_delete() {
        return deletion_page(&s, &a, &selection, &plan, false);
    }
    let removed = s.profiles.delete_profiles(&selection, &a.username).await?;
    if removed != selection.len() as u64 {
        return Err(Error::internal("The profile deletion result is inconsistent.").into());
    }
    deletion_page(&s, &a, &selection, &plan, true)
}
async fn configuration(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    let revisions = s.configurations.list_config_revisions().await?;
    let document = revisions
        .iter()
        .find(|r| r.active)
        .map(|r| r.document.clone())
        .unwrap_or(default_configuration()?.into_value());
    render(
        &s,
        "configuration.html",
        json!({"title":"Configuration","revisions":revisions,"document":serde_json::to_string_pretty(&document).map_err(|_|invalid())?}),
        Some(&a),
        StatusCode::OK,
    )
}
async fn configuration_create(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(
        request,
        s.max_json_bytes,
        &["csrf_token", "document", "note"],
    )
    .await?;
    csrf(&s, &a, &h, &f)?;
    let document = ValidatedConfiguration::new(f.json("document", None)?)?;
    s.configurations
        .create_config_revision(&document, &a.username, Some(f.optional("note", 2000)?))
        .await?;
    Ok(Redirect::to("/configuration").into_response())
}
async fn configuration_activate(
    State(s): State<WebState>,
    Path(id): Path<i64>,
    request: Request,
) -> HttpResult<Response> {
    if id < 1 {
        return Err(invalid());
    }
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(request, s.max_json_bytes, &["csrf_token"]).await?;
    csrf(&s, &a, &h, &f)?;
    s.configurations.activate_config(id, &a.username).await?;
    Ok(Redirect::to("/configuration").into_response())
}
async fn clients(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    render(
        &s,
        "clients.html",
        json!({"title":"Clients","agents":s.agents.list_agents().await?}),
        Some(&a),
        StatusCode::OK,
    )
}
/// The code tells the app its one-time secret and where the server is at home.
async fn enrollment(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(
        request,
        s.max_json_bytes,
        &["csrf_token", "label", "lifetime_minutes"],
    )
    .await?;
    csrf(&s, &a, &h, &f)?;
    let code = s
        .agents
        .create_enrollment_code(
            &a.username,
            Some(f.optional("label", 256)?),
            f.number("lifetime_minutes", 1, 1440, Some(15))?,
        )
        .await?;
    render(
        &s,
        "enrollment.html",
        json!({"title":"Enrollment code","code":format!("{}#{code}", s.private_origin)}),
        Some(&a),
        StatusCode::OK,
    )
}
async fn agent_revoke(
    State(s): State<WebState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(request, s.max_json_bytes, &["csrf_token"]).await?;
    csrf(&s, &a, &h, &f)?;
    s.agents.revoke_agent(id, &a.username).await?;
    Ok(Redirect::to("/clients").into_response())
}
async fn storage(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    let (archives, locations, diagnostics) = tokio::try_join!(
        s.archives.list_server_archives(),
        s.archives.storage_locations(),
        s.archives.diagnostics()
    )?;
    render(
        &s,
        "storage.html",
        json!({"title":"Storage","archives":archives,"locations":locations,"diagnostics":diagnostics}),
        Some(&a),
        StatusCode::OK,
    )
}
async fn storage_register(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(
        request,
        s.max_json_bytes,
        &[
            "csrf_token",
            "location_key",
            "archive_uuid",
            "scanner_source_id",
            "scanner_relative_prefix",
            "clear_scanner_binding",
            "enabled",
        ],
    )
    .await?;
    csrf(&s, &a, &h, &f)?;
    let scanner = f.optional("scanner_source_id", 36)?.trim();
    let prefix = f.optional("scanner_relative_prefix", 1024)?.trim();
    let source = if scanner.is_empty() {
        None
    } else {
        Some(scanner.parse().map_err(|_| invalid())?)
    };
    s.archives
        .register_server_archive(
            ArchiveRegistration {
                location_key: f.required("location_key", 128)?,
                archive_uuid: f
                    .required("archive_uuid", 36)?
                    .parse()
                    .map_err(|_| invalid())?,
                enabled: f.boolean("enabled")?,
                scanner_source_id: source,
                scanner_relative_prefix: if prefix.is_empty() {
                    None
                } else {
                    Some(prefix)
                },
                clear_scanner_binding: f.boolean("clear_scanner_binding")?,
            },
            &a.username,
        )
        .await?;
    Ok(Redirect::to("/storage").into_response())
}
fn parse_jobs_cursor(cursor: &str) -> HttpResult<JobListCursor> {
    let (created, id) = cursor.split_once('.').ok_or_else(invalid)?;
    let micros: i64 = created.parse().map_err(|_| invalid())?;
    if created != micros.to_string() {
        return Err(invalid());
    }
    let created_at = DateTime::<Utc>::from_timestamp_micros(micros)
        .filter(|timestamp| (1..=9999).contains(&timestamp.year()))
        .ok_or_else(invalid)?;
    let parsed_id = Uuid::parse_str(id).map_err(|_| invalid())?;
    if parsed_id.is_nil() || id != parsed_id.to_string() {
        return Err(invalid());
    }
    Ok(JobListCursor {
        created_at,
        id: parsed_id,
    })
}

fn parse_jobs_query(raw: Option<&str>) -> HttpResult<JobListQuery> {
    let raw = raw.unwrap_or_default();
    let bytes = raw.as_bytes();
    if bytes.len() > 512
        || (!raw.is_empty() && raw.split('&').any(|part| !part.contains('=')))
        || bytes.iter().enumerate().any(|(index, byte)| {
            *byte == b'%'
                && bytes
                    .get(index + 1..index + 3)
                    .is_none_or(|hex| !hex.iter().all(u8::is_ascii_hexdigit))
        })
    {
        return Err(invalid());
    }
    let mut fields = BTreeMap::new();
    for (key, value) in url::form_urlencoded::parse(bytes) {
        if !["view", "profile", "older", "newer"].contains(&key.as_ref())
            || value.bytes().any(|byte| byte.is_ascii_control())
            || fields.insert(key, value).is_some()
        {
            return Err(invalid());
        }
    }
    let view = match fields.get("view").map(|value| value.as_ref()) {
        None | Some("active") => JobListView::Active,
        Some("history") => JobListView::History,
        _ => return Err(invalid()),
    };
    let pinned_username = fields
        .get("profile")
        .filter(|value| !value.trim().is_empty())
        .map(|value| scrapper_core::profiles::normalize_username(value))
        .transpose()?;
    let position = match (fields.get("older"), fields.get("newer")) {
        (Some(cursor), None) => JobListPosition::Older(parse_jobs_cursor(cursor)?),
        (None, Some(cursor)) => JobListPosition::Newer(parse_jobs_cursor(cursor)?),
        (None, None) => JobListPosition::Newest,
        (Some(_), Some(_)) => return Err(invalid()),
    };
    Ok(JobListQuery {
        view,
        pinned_username,
        position,
    })
}

fn jobs_query_string(
    view: JobListView,
    profile: Option<&str>,
    position: JobListPosition,
) -> String {
    let mut encoded = url::form_urlencoded::Serializer::new(String::new());
    if view == JobListView::History {
        encoded.append_pair("view", "history");
    }
    if let Some(profile) = profile {
        encoded.append_pair("profile", profile);
    }
    let cursor = match position {
        JobListPosition::Older(cursor) => Some(("older", cursor)),
        JobListPosition::Newer(cursor) => Some(("newer", cursor)),
        JobListPosition::Newest => None,
    };
    if let Some((name, cursor)) = cursor {
        encoded.append_pair(
            name,
            &format!("{}.{}", cursor.created_at.timestamp_micros(), cursor.id),
        );
    }
    let encoded = encoded.finish();
    if encoded.is_empty() {
        encoded
    } else {
        format!("?{encoded}")
    }
}

fn jobs_url(view: JobListView, profile: Option<&str>, position: JobListPosition) -> String {
    format!("/jobs{}", jobs_query_string(view, profile, position))
}

fn jobs_page_context(selection: &JobListQuery, page: JobListPage) -> Value {
    let profile = selection.pinned_username.as_deref();
    let latest_page = selection.position == JobListPosition::Newest;
    let active = selection.view == JobListView::Active;
    let queue_cleanup_available = active
        && page.jobs.iter().any(|job| {
            job.can_cancel
                && job.queue_cancel_blocker.is_none()
                && matches!(job.state.as_str(), "queued" | "paused")
        });
    json!({
        "title": "Jobs",
        "jobs": page.jobs,
        "all_enabled_schedule": page.all_enabled_schedule,
        "active": active,
        "queue_cleanup_available": queue_cleanup_available,
        "profile_filter": profile,
        "active_url": jobs_url(JobListView::Active, profile, JobListPosition::Newest),
        "history_url": jobs_url(JobListView::History, profile, JobListPosition::Newest),
        "clear_url": jobs_url(selection.view, None, JobListPosition::Newest),
        "first_url": (!latest_page).then(|| jobs_url(selection.view, profile, JobListPosition::Newest)),
        "older_url": page.older.map(|cursor| jobs_url(selection.view, profile, JobListPosition::Older(cursor))),
        "newer_url": page.newer.map(|cursor| jobs_url(selection.view, profile, JobListPosition::Newer(cursor))),
        "query_suffix": jobs_query_string(selection.view, profile, selection.position),
        "refresh_url": jobs_url(selection.view, profile, selection.position),
    })
}

async fn jobs(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    let query = parse_jobs_query(request.uri().query())?;
    let page = s.jobs.list_jobs(&query).await?;
    render(
        &s,
        "jobs.html",
        jobs_page_context(&query, page),
        Some(&a),
        StatusCode::OK,
    )
}
fn queue_cancel_query(raw: Option<&str>) -> HttpResult<JobListQuery> {
    let query = parse_jobs_query(raw)?;
    if query.view != JobListView::Active {
        return Err(invalid());
    }
    Ok(query)
}

fn queue_cancel_review_fields(bytes: &[u8]) -> HttpResult<(Form, Vec<Uuid>)> {
    let mut csrf = BTreeMap::new();
    let mut selection = Vec::new();
    for (key, value) in url::form_urlencoded::parse(bytes) {
        match key.as_ref() {
            "csrf_token" => {
                if csrf.insert(key.into_owned(), value.into_owned()).is_some() {
                    return Err(invalid());
                }
            }
            "job_id" if selection.len() < MAX_QUEUE_CANCEL_JOBS => {
                let id = Uuid::parse_str(&value).map_err(|_| invalid())?;
                if value.as_ref() != id.to_string() {
                    return Err(invalid());
                }
                selection.push(id);
            }
            _ => return Err(invalid()),
        }
    }
    validate_queue_cancel_job_ids(&selection)?;
    Ok((Form(csrf), selection))
}

fn queue_cancel_review_proof(
    s: &WebState,
    admin: &Admin,
    query_suffix: &str,
    selection_json: &str,
) -> HttpResult<String> {
    let mut mac = Hmac::<Sha256>::new_from_slice(&s.session_secret)
        .map_err(|_| Error::internal("The administration session key is invalid."))?;
    mac.update(b"admin-queue-cancel-review-v1");
    for part in [admin.token.as_str(), query_suffix, selection_json] {
        mac.update(&(part.len() as u64).to_be_bytes());
        mac.update(part.as_bytes());
    }
    Ok(hex::encode(mac.finalize().into_bytes()))
}

fn validate_queue_cancel_preview(
    ids: &[Uuid],
    query: &JobListQuery,
    preview: &[QueueCancelPreview],
) -> HttpResult<()> {
    let expected: BTreeSet<_> = ids.iter().copied().collect();
    let actual: BTreeSet<_> = preview.iter().map(|job| job.target.job_id).collect();
    if preview.len() != expected.len() || actual != expected {
        return Err(Error::internal("The queue cancellation review is inconsistent.").into());
    }
    if let Some(profile) = &query.pinned_username
        && preview
            .iter()
            .any(|job| job.pinned_username.as_ref() != Some(profile))
    {
        return Err(Error::conflict("Select jobs that match the current profile filter.").into());
    }
    Ok(())
}

fn queue_cancel_result(
    s: &WebState,
    admin: &Admin,
    query: &JobListQuery,
    cancelled: Option<usize>,
) -> HttpResult<Response> {
    let return_url = jobs_url(query.view, query.pinned_username.as_deref(), query.position);
    render(
        s,
        "queue_cancel.html",
        json!({
            "title": if cancelled.is_some() { "Queue updated" } else { "Queue cleanup blocked" },
            "cancelled": cancelled,
            "blocked": cancelled.is_none(),
            "return_url": return_url,
        }),
        Some(admin),
        if cancelled.is_some() {
            StatusCode::OK
        } else {
            StatusCode::CONFLICT
        },
    )
}

async fn queue_cancel_confirmation(
    State(s): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let admin = admin(&s, &h).await?;
    let query = queue_cancel_query(request.uri().query())?;
    let bytes = form_body(request, s.max_json_bytes.min(4_096)).await?;
    let (fields, ids) = queue_cancel_review_fields(&bytes)?;
    origin_bound_csrf(&s, &admin, &h, &fields)?;
    let preview = match s.jobs.preview_queue_cancel(&ids).await {
        Ok(preview) => preview,
        Err(error) if matches!(error.kind, ErrorKind::Conflict | ErrorKind::NotFound) => {
            return queue_cancel_result(&s, &admin, &query, None);
        }
        Err(error) => return Err(error.into()),
    };
    validate_queue_cancel_preview(&ids, &query, &preview)?;
    let selection: Vec<_> = preview.iter().map(|job| &job.target).collect();
    let selection_json = serde_json::to_string(&selection)
        .map_err(|_| Error::internal("The queue cancellation review could not be encoded."))?;
    let suffix = jobs_query_string(query.view, query.pinned_username.as_deref(), query.position);
    let review_proof = queue_cancel_review_proof(&s, &admin, &suffix, &selection_json)?;
    render(
        &s,
        "queue_cancel.html",
        json!({
            "title": "Review queue cancellation",
            "jobs": preview,
            "count": selection.len(),
            "selection_json": selection_json,
            "review_proof": review_proof,
            "return_url": format!("/jobs{suffix}"),
            "query_suffix": suffix,
        }),
        Some(&admin),
        StatusCode::OK,
    )
}

async fn queue_cancel(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let h = request.headers().clone();
    let admin = admin(&s, &h).await?;
    let query = queue_cancel_query(request.uri().query())?;
    let fields = form(
        request,
        s.max_json_bytes.min(16_384),
        &["csrf_token", "selection_json", "review_proof", "confirm"],
    )
    .await?;
    origin_bound_csrf(&s, &admin, &h, &fields)?;
    if fields.required("confirm", 32)? != "cancel_queued_jobs" {
        return Err(invalid());
    }
    let selection_json = fields.required("selection_json", 12_000)?;
    let proof = fields.required("review_proof", 64)?;
    let suffix = jobs_query_string(query.view, query.pinned_username.as_deref(), query.position);
    let expected = queue_cancel_review_proof(&s, &admin, &suffix, selection_json)?;
    if !security::constant_time_text(proof, &expected) {
        return Err(forbidden());
    }
    let selection: Vec<QueueCancelTarget> =
        serde_json::from_str(selection_json).map_err(|_| invalid())?;
    let cancelled = match s.jobs.cancel_queue_jobs(&selection, &admin.username).await {
        Ok(cancelled) => cancelled,
        Err(error) if matches!(error.kind, ErrorKind::Conflict | ErrorKind::NotFound) => {
            return queue_cancel_result(&s, &admin, &query, None);
        }
        Err(error) => return Err(error.into()),
    };
    if cancelled != selection.len() {
        return Err(Error::internal("The queue cancellation result is inconsistent.").into());
    }
    queue_cancel_result(&s, &admin, &query, Some(cancelled))
}

async fn job_cancel(
    State(s): State<WebState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let query = parse_jobs_query(request.uri().query())?;
    let f = form(request, s.max_json_bytes, &["csrf_token"]).await?;
    csrf(&s, &a, &h, &f)?;
    s.jobs.cancel_job(id, &a.username).await?;
    Ok(Redirect::to(&jobs_url(
        query.view,
        query.pinned_username.as_deref(),
        query.position,
    ))
    .into_response())
}
async fn audit(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    render(
        &s,
        "audit.html",
        json!({"title":"Audit","events":s.administration.recent_audit(100).await?}),
        Some(&a),
        StatusCode::OK,
    )
}
async fn style() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("../static/style.css"),
    )
}
async fn script() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../static/app.js"),
    )
}
#[cfg(test)]
#[path = "compact_http.rs"]
mod compact_http;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[tokio::test]
    async fn compact_routes_require_admin() {
        use scrapper_postgres as pg;
        use tower::ServiceExt;
        let pool = sqlx::PgPool::connect_lazy("postgres://localhost/unused").unwrap();
        pool.close().await;
        let profiles = Arc::new(pg::profiles::ProfileRepository::new(pool.clone()));
        let state = WebState {
            photos: Arc::new(CatalogProbe),
            sessions: Arc::new(SessionProbe {
                username: "test".into(),
                revoked: Mutex::new(Vec::new()),
            }),
            profiles,
            configurations: Arc::new(pg::configurations::ConfigurationRepository::new(
                pool.clone(),
            )),
            agents: Arc::new(pg::agents::AgentAdministrationRepository::new(pool.clone())),
            archives: Arc::new(pg::archives::ArchiveRegistryRepository::new(pool.clone())),
            administration: Arc::new(pg::administration::AdministrationReadRepository::new(
                pool.clone(),
            )),
            jobs: Arc::new(pg::jobs::JobAdministrationRepository::new(pool)),
            templates: Arc::new(templates().unwrap()),
            username: "test".into(),
            password: Arc::new("test".into()),
            session_secret: Arc::new(vec![7; 32]),
            session_hours: 1,
            remember_days: 1,
            max_json_bytes: 4096,
            private_origin: "https://example.invalid".into(),
            public_origin: None,
            login_limiter: Arc::new(
                LoginLimiter::new(4, StdDuration::from_secs(30), StdDuration::from_secs(30))
                    .unwrap(),
            ),
        };
        let app = router(state);
        for (method, path, expected) in [
            ("GET", "/photos", StatusCode::SEE_OTHER),
            ("POST", "/profiles/1/archive", StatusCode::SEE_OTHER),
            ("GET", "/jobs", StatusCode::SEE_OTHER),
            ("POST", "/jobs/queue-cancel/confirm", StatusCode::SEE_OTHER),
            (
                "POST",
                "/jobs/00000000-0000-4000-8000-000000000001/cancel",
                StatusCode::SEE_OTHER,
            ),
            ("POST", "/jobs/queue-cancel", StatusCode::SEE_OTHER),
            ("GET", "/configuration", StatusCode::SEE_OTHER),
            ("POST", "/configuration", StatusCode::SEE_OTHER),
            ("POST", "/configuration/1/activate", StatusCode::SEE_OTHER),
            ("GET", "/clients", StatusCode::SEE_OTHER),
            ("POST", "/clients/enrollment", StatusCode::SEE_OTHER),
            (
                "POST",
                "/clients/00000000-0000-4000-8000-000000000001/revoke",
                StatusCode::SEE_OTHER,
            ),
            ("GET", "/storage", StatusCode::SEE_OTHER),
            ("POST", "/storage", StatusCode::SEE_OTHER),
        ] {
            let req = Request::builder()
                .method(method)
                .uri(path)
                .body(axum::body::Body::empty())
                .unwrap();
            assert_eq!(app.clone().oneshot(req).await.unwrap().status(), expected);
        }
        for (uri, ids) in [
            ("/photos", (2..=51).rev().collect::<Vec<_>>()),
            ("/photos?before=2", vec![1]),
        ] {
            let req = Request::builder()
                .uri(uri)
                .header(header::COOKIE, format!("{SESSION_COOKIE}=fixture"))
                .body(axum::body::Body::empty())
                .unwrap();
            let response = app.clone().oneshot(req).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let body = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
            let html = std::str::from_utf8(&body).unwrap();
            let actual = html
                .split("<bdi>사진-")
                .skip(1)
                .map(|s| {
                    s.split_once(".jpg</bdi>")
                        .unwrap()
                        .0
                        .parse::<i64>()
                        .unwrap()
                })
                .collect::<Vec<_>>();
            assert_eq!(actual, ids);
            assert_eq!(html.contains("href=\"/photos?before=2\""), uri == "/photos");
        }
        // A program gets the same facts as data, without the token of the forms.
        let req = Request::builder()
            .uri("/photos?before=2")
            .header(header::COOKIE, format!("{SESSION_COOKIE}=fixture"))
            .header(header::ACCEPT, "application/json")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.clone().oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
        let facts: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(facts["page"]["photos"][0]["file_id"], 1);
        assert_eq!(facts.get("csrf"), None);
    }
    struct CatalogProbe;
    #[async_trait::async_trait]
    impl scrapper_core::photo_catalog::PhotoCatalog for CatalogProbe {
        async fn photo_page(
            &self,
            before: Option<i64>,
        ) -> scrapper_core::Result<scrapper_core::photo_catalog::PhotoPage> {
            use scrapper_core::photo_catalog::PhotoPage;
            assert!(matches!(before, None | Some(2)));
            let photos = (1..before.unwrap_or(52))
                .rev()
                .map(|id| {
                    serde_json::from_value(json!({
                        "file_id":id, "filename":format!("사진-{id}.jpg"), "byte_size":42,
                        "sha256":"a".repeat(64), "blake3":"b".repeat(64),
                        "locations":[{"relative_path":format!("folder/{id}.jpg")}], "sources":[]
                    }))
                    .unwrap()
                })
                .collect();
            PhotoPage::from_descending(photos)
        }
    }
    struct SessionProbe {
        username: String,
        revoked: Mutex<Vec<String>>,
    }
    #[async_trait::async_trait]
    impl AdminSessions for SessionProbe {
        async fn create_admin_session(
            &self,
            _username: &str,
            _token: &str,
            _expires_at: chrono::DateTime<Utc>,
        ) -> scrapper_core::Result<()> {
            Ok(())
        }
        async fn admin_session(&self, _token: &str) -> scrapper_core::Result<Option<AdminSession>> {
            Ok(Some(AdminSession {
                username: self.username.clone(),
                expires_at: Utc::now() + Duration::hours(1),
            }))
        }
        async fn revoke_admin_session(&self, token: &str) -> scrapper_core::Result<()> {
            self.revoked
                .lock()
                .expect("revocation lock")
                .push(token.into());
            Ok(())
        }
    }
    #[test]
    fn administrative_controls_only_offer_supported_revocation_and_cancellation() {
        let env = templates().unwrap();
        let clients = env
            .get_template("clients.html")
            .unwrap()
            .render(template_value(&json!({
                "title":"Clients","username":"fixture","csrf":"fixture",
                "agents":[{"id":"active","name":"Active","enabled":true},
                          {"id":"revoked","name":"Revoked","enabled":false}]
            })))
            .unwrap();
        assert!(clients.contains("action=\"/clients/active/revoke\""));
        assert!(clients.contains("Revoke access"));
        assert!(!clients.contains("/clients/revoked/revoke"));
        assert!(!clients.contains("Enable client"));
        assert!(clients.contains("Enroll this client again"));
        assert!(clients.contains("unique client name"));
        for state in [
            "queued",
            "paused",
            "leased",
            "running",
            "processing",
            "succeeded",
            "failed",
            "cancelled",
        ] {
            let cancellable = ["queued", "paused", "leased", "running"].contains(&state);
            let queue_eligible = ["queued", "paused"].contains(&state);
            let jobs = env
                .get_template("jobs.html")
                .unwrap()
                .render(template_value(&json!({
                    "title":"Jobs","username":"fixture","csrf":"fixture",
                    "jobs":[{
                        "id":"owned","state":state,"can_cancel":cancellable,
                        "phase":"Fixture phase","created_at":"2026-11-15T12:00:00Z",
                        "pinned_username":"fixture","configuration_revision_id":7,
                        "configuration_revision_number":4
                    }],
                    "query_suffix":"?profile=fixture",
                    "queue_cleanup_available":queue_eligible
                })))
                .unwrap();
            assert_eq!(
                jobs.contains("action=\"/jobs/owned/cancel?profile=fixture\""),
                ["leased", "running"].contains(&state)
            );
            assert_eq!(
                jobs.contains("action=\"/jobs/queue-cancel/confirm?profile=fixture\""),
                queue_eligible
            );
            assert_eq!(
                jobs.contains("name=\"job_id\" value=\"owned\""),
                queue_eligible
            );
        }
    }
    #[test]
    fn jobs_show_all_enabled_skips_even_when_no_jobs_were_scheduled() {
        let context = jobs_page_context(
            &parse_jobs_query(None).unwrap(),
            JobListPage {
                jobs: Vec::new(),
                all_enabled_schedule: Some(scrapper_core::control::AllEnabledSchedule {
                    campaign_id: Uuid::new_v4(),
                    created_at: Utc::now(),
                    scheduled_count: 0,
                    skipped_profiles: vec!["existing.fixture".into()],
                }),
                newer: None,
                older: None,
            },
        );
        let html = templates()
            .unwrap()
            .get_template("jobs.html")
            .unwrap()
            .render(template_value(&context))
            .unwrap();
        assert!(html.contains("0 scheduled · 1 skipped"));
        assert!(html.contains("<li>@existing.fixture</li>"));
        assert!(!html.contains("id=\"queue-cleanup\""));
    }

    #[test]
    fn jobs_show_queue_blockers_beside_selectable_jobs() {
        let env = templates().unwrap();
        let jobs = env.get_template("jobs.html").unwrap();
        let reasons = [
            (
                "browser_reserved",
                "A browser slot is still reserved for this job.",
            ),
            ("awaiting_upload", "Original photo upload is pending."),
            (
                "unsettled_assets",
                "Photo upload or receipt work is still unsettled.",
            ),
            (
                "unsettled_processing",
                "Server verification or publication is still pending.",
            ),
            (
                "state_changed",
                "This job is unavailable for queue cancellation.",
            ),
        ];
        let mut rows: Vec<_> = reasons
            .iter()
            .map(|(blocker, _)| {
                json!({
                    "id": blocker,
                    "state": "queued",
                    "phase": "Waiting to start",
                    "can_cancel": false,
                    "pinned_username": "fixture",
                    "created_at": "2026-11-17T00:00:00Z",
                    "configuration_revision_number": 4,
                    "configuration_revision_id": 7,
                    "queue_cancel_blocker": blocker,
                })
            })
            .collect();
        rows.push(json!({
            "id": "selectable",
            "state": "queued",
            "phase": "Waiting to start",
            "can_cancel": true,
            "pinned_username": "fixture",
            "created_at": "2026-11-17T00:00:00Z",
            "configuration_revision_number": 4,
            "configuration_revision_id": 7,
        }));
        let html = jobs
            .render(template_value(&json!({
                "title":"Jobs","username":"fixture","csrf":"fixture",
                "jobs":rows,"active":true,"queue_cleanup_available":true,
                "query_suffix":"?profile=fixture",
            })))
            .unwrap();
        assert!(html.contains("action=\"/jobs/queue-cancel/confirm?profile=fixture\""));
        assert!(html.contains("name=\"job_id\" value=\"selectable\""));
        for (blocker, explanation) in reasons {
            assert!(html.contains(explanation));
            assert!(!html.contains(&format!("name=\"job_id\" value=\"{blocker}\"")));
        }
        assert!(html.contains("resume it from Current or restore it from Saved"));
    }
    #[test]
    fn queue_cancel_review_accepts_only_unique_bounded_canonical_job_ids() {
        let mut form = url::form_urlencoded::Serializer::new(String::new());
        form.append_pair("csrf_token", "fixture");
        let ids: Vec<_> = (1..=MAX_QUEUE_CANCEL_JOBS)
            .map(|i| Uuid::from_u128(i as u128))
            .collect();
        for id in &ids {
            form.append_pair("job_id", &id.to_string());
        }
        let full_form = form.finish();
        let (csrf, selection) = queue_cancel_review_fields(full_form.as_bytes()).unwrap();
        assert_eq!(csrf.required("csrf_token", 64).unwrap(), "fixture");
        assert_eq!(selection, ids);
        let id = "12345678-1234-1234-1234-123456789abc";
        for body in [
            "csrf_token=fixture".into(),
            "job_id=00000000-0000-0000-0000-000000000000".into(),
            format!("job_id={}", id.to_uppercase()),
            format!("job_id={id}&job_id={id}"),
            format!("job_id={id}&csrf_token=one&csrf_token=two"),
            format!("job_id={id}&state=queued"),
            format!("{full_form}&job_id={id}"),
        ] {
            assert!(queue_cancel_review_fields(body.as_bytes()).is_err());
        }
        assert!(queue_cancel_query(Some("view=history")).is_err());
    }
    #[test]
    fn jobs_query_is_bounded_canonical_and_preserved_in_keyset_links() {
        let cursor = "1773741560123456.12345678-1234-1234-1234-123456789abc";
        let oldest = format!("view=history&profile=%40Owner.Name_&older={cursor}");
        let parsed = parse_jobs_query(Some(&oldest)).unwrap();
        assert_eq!(parsed.pinned_username.as_deref(), Some("owner.name_"));
        let url = jobs_url(
            parsed.view,
            parsed.pinned_username.as_deref(),
            parsed.position,
        );
        let canonical = url.strip_prefix("/jobs?").unwrap();
        assert_eq!(
            canonical,
            format!("view=history&profile=owner.name_&older={cursor}")
        );
        assert_eq!(parse_jobs_query(Some(canonical)).unwrap(), parsed);
        assert_eq!(parse_jobs_query(None).unwrap().view, JobListView::Active);
        assert!(
            parse_jobs_query(Some("profile="))
                .unwrap()
                .pinned_username
                .is_none()
        );
        for invalid in [
            "a=b",
            "view=both",
            "view=active&view=history",
            "profile=a&%70rofile=b",
            "profile=%40..",
            "profile=%zz",
            "profile=a%0a",
            "profile=%FF",
            "profile",
            "profile=owner&&view=active",
            "profile=a%26b",
            "older=0",
            "older=0.00000000-0000-0000-0000-000000000000",
            "older=-9223372036854775808.12345678-1234-1234-1234-123456789abc",
            "older=01773741560123456.12345678-1234-1234-1234-123456789abc",
            "older=1773741560123456.12345678-1234-1234-1234-123456789ABC",
        ] {
            assert!(parse_jobs_query(Some(invalid)).is_err(), "{invalid}");
        }
        assert!(parse_jobs_query(Some(&format!("older={cursor}&newer={cursor}"))).is_err());
        assert!(parse_jobs_query(Some(&"a".repeat(513))).is_err());
    }
    #[test]
    fn jobs_refresh_preserves_the_view_and_cursor_without_reloading_automatically() {
        let cursor =
            parse_jobs_cursor("1773741560123456.12345678-1234-1234-1234-123456789abc").unwrap();
        for query in [
            None,
            Some("profile=fixture"),
            Some("view=history&profile=fixture"),
            Some("profile=fixture&older=1773741560123456.12345678-1234-1234-1234-123456789abc"),
        ] {
            let context = jobs_page_context(
                &parse_jobs_query(query).unwrap(),
                JobListPage {
                    jobs: Vec::new(),
                    all_enabled_schedule: None,
                    older: Some(cursor),
                    newer: None,
                },
            );
            let rendered = templates()
                .unwrap()
                .get_template("jobs.html")
                .unwrap()
                .render(template_value(&context))
                .unwrap();
            assert!(!rendered.contains("data-refresh"));
            let suffix = query.unwrap_or_default();
            let url = if suffix.is_empty() {
                "/jobs".into()
            } else {
                format!("/jobs?{suffix}")
            };
            assert_eq!(context["refresh_url"], url);
            assert!(rendered.contains(">Refresh</a>"));
        }
    }
    #[test]
    fn storage_distinguishes_database_connectivity_and_archive_proof() {
        let page = templates().unwrap();
        let page = page.get_template("storage.html").unwrap();
        let html=page.render(template_value(&json!({
            "title":"Storage","username":"fixture","csrf":"test",
            "diagnostics":{"standalone":true,"encrypted_connection":true,"control_version":9},
            "archives":[{"location_name":"<nas>","verification_status":"unavailable","enabled":true}]
        }))).unwrap();
        assert!(html.contains("Dedicated") && html.contains("TLS connected"));
        assert!(html.contains("unavailable") && html.contains("Never verified"));
        assert!(html.contains("&lt;nas&gt;") && !html.contains("<nas>"));
        assert!(!html.contains("name=\"scanner_source_id\""));
    }

    #[test]
    fn every_page_template_compiles_and_escapes_profile_fields() {
        let env = templates().expect("templates");
        let text=env.get_template("profiles.html").expect("page").render(template_value(&json!({"title":"Profiles","username":"fixture","csrf":"test-csrf","profiles":[{"id":1,"username":"<script>fixture</script>","folder":"a\" autofocus=\"true","enabled":true,"row_version":1,"display_order":1,"selection_weight":1,"overrides":{"sample":"</textarea><script>fixture</script>"}}]}))).expect("render");
        assert!(!text.contains("<script>fixture</script>"));
        assert!(text.contains("&lt;script&gt;"));
        assert!(text.contains("name=\"row_version\" value=\"1\""));
        assert!(text.contains("name=\"csrf_token\" value=\"test-csrf\""));
        for name in [
            "login.html",
            "dashboard.html",
            "configuration.html",
            "clients.html",
            "enrollment.html",
            "storage.html",
            "jobs.html",
            "queue_cancel.html",
            "audit.html",
        ] {
            env.get_template(name).expect("compiled").render(template_value(&json!({"title":"Fixture","username":"fixture","csrf":"fixture","stats":{},"document":"{}"}))).expect("render");
        }
    }
    #[test]
    fn deletion_confirmation_escapes_targets_and_only_offers_allowed_commit() {
        let env = templates().unwrap();
        for (allowed, completed, offers_commit) in [
            (true, false, true),
            (false, false, false),
            (true, true, false),
        ] {
            let text = env
                .get_template("profile_delete.html")
                .unwrap()
                .render(template_value(&json!({
                    "title":"Delete profiles","username":"fixture","csrf":"fixture",
                    "profiles":[{"id":1,"username":"<script>fixture</script>","row_version":2,"unfinished_jobs":if allowed {0} else {1}}],
                    "selection_json":"[{\"id\":1,\"row_version\":2}]",
                    "count":1,"can_delete":allowed,"completed":completed
                })))
                .unwrap();
            // MiniJinja's HTML formatter also encodes '/' as '&#x2f;'. Both
            // slash spellings are safe; the complete tag brackets must escape.
            let escaped_targets = text.replace("&#x2f;", "/");
            assert!(escaped_targets.contains("&lt;script&gt;fixture&lt;/script&gt;"));
            assert!(!text.contains("<script>fixture</script>"));
            assert_eq!(text.contains("action=\"/profiles/delete\""), offers_commit);
            assert_eq!(
                text.contains("name=\"confirm\" value=\"delete_profiles\""),
                offers_commit
            );
            if offers_commit {
                assert!(text.contains(
                    "name=\"selection_json\" value=\"[{&quot;id&quot;:1,&quot;row_version&quot;:2}]\""
                ));
                assert!(!text.contains("value=\"[{\"id\":1"));
            }
            if !allowed {
                assert!(text.contains("Nothing was deleted"));
                assert!(text.contains("1 unfinished job"));
            }
            if completed {
                assert!(text.contains("Photos and download history remain saved"));
            }
        }
    }
    #[test]
    fn signing_in_leads_back_only_to_a_screen_of_this_program() {
        assert_eq!(return_to(Some("/app/profiles")), Some("/app/profiles"));
        for other in [
            None,
            Some("/"),
            Some("//evil.invalid"),
            Some("https://evil.invalid/app"),
            Some("/app/../jobs"),
        ] {
            assert_eq!(return_to(other), None, "{other:?}");
        }
    }
    #[test]
    fn cookie_binding_rejects_duplicate_or_malformed_session() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            "ig_control_session=abc; other=def".parse().expect("header"),
        );
        assert_eq!(cookie(&h, SESSION_COOKIE), Some("abc".into()));
        h.append(
            header::COOKIE,
            "ig_control_session=second".parse().expect("header"),
        );
        assert!(cookie(&h, SESSION_COOKIE).is_none());
    }
    #[test]
    fn secure_session_cookie_is_host_only_and_expires_explicitly() {
        let mut r = StatusCode::OK.into_response();
        set_cookie(
            &mut r,
            SESSION_COOKIE,
            "synthetic-token",
            "/",
            2_592_000,
            true,
        )
        .expect("cookie");
        let h = r.headers()[header::SET_COOKIE].to_str().expect("header");
        for required in [
            "HttpOnly",
            "SameSite=Strict",
            "Secure",
            "Path=/",
            "Max-Age=2592000",
        ] {
            assert!(h.contains(required));
        }
        assert!(!h.contains("Domain="));
    }
    #[tokio::test]
    async fn session_for_a_replaced_admin_identity_is_revoked_and_rejected() {
        let stale = SessionProbe {
            username: "previous-admin".into(),
            revoked: Mutex::new(Vec::new()),
        };
        assert!(
            current_admin_session(&stale, "current-admin", "stale-token")
                .await
                .expect("session lookup")
                .is_none()
        );
        assert_eq!(
            stale.revoked.lock().expect("revocation lock").as_slice(),
            ["stale-token"]
        );

        let current = SessionProbe {
            username: "current-admin".into(),
            revoked: Mutex::new(Vec::new()),
        };
        assert!(
            current_admin_session(&current, "current-admin", "current-token")
                .await
                .expect("session lookup")
                .is_some()
        );
        assert!(current.revoked.lock().expect("revocation lock").is_empty());
    }
    #[test]
    fn repository_session_tokens_are_credential_bound_and_non_revealing() {
        let secret = b"owned-session-signing-secret-for-test";
        let token = repository_session_token(secret, "admin", "first-password", "browser-token")
            .expect("repository token");
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(!token.contains("admin"));
        assert!(!token.contains("first-password"));
        assert_eq!(
            token,
            repository_session_token(secret, "admin", "first-password", "browser-token")
                .expect("stable repository token")
        );
        for changed in [
            repository_session_token(secret, "admin", "second-password", "browser-token"),
            repository_session_token(secret, "other-admin", "first-password", "browser-token"),
            repository_session_token(secret, "admin", "first-password", "other-token"),
            repository_session_token(
                b"other-owned-session-signing-secret",
                "admin",
                "first-password",
                "browser-token",
            ),
        ] {
            assert_ne!(token, changed.expect("changed repository token"));
        }
    }
    #[test]
    fn login_limit_is_bounded_resets_and_blocks_at_the_configured_threshold() {
        let limiter = LoginLimiter::new(3, StdDuration::from_secs(10), StdDuration::from_secs(20))
            .expect("login limiter");
        let now = Instant::now();
        for offset in [0, 1] {
            let LoginAdmission::Allowed(permit) = limiter
                .admit(now + StdDuration::from_secs(offset))
                .expect("admission")
            else {
                panic!("attempt below the limit must be admitted");
            };
            assert!(
                limiter
                    .failed(permit, now + StdDuration::from_secs(offset))
                    .expect("failed attempt")
                    .is_none()
            );
        }
        let LoginAdmission::Allowed(threshold) = limiter
            .admit(now + StdDuration::from_secs(2))
            .expect("threshold admission")
        else {
            panic!("the threshold attempt must be evaluated");
        };
        assert_eq!(
            limiter
                .failed(threshold, now + StdDuration::from_secs(2))
                .expect("threshold failure"),
            Some(StdDuration::from_secs(20))
        );
        let LoginAdmission::Blocked {
            retry_after,
            newly_blocked,
        } = limiter
            .admit(now + StdDuration::from_secs(3))
            .expect("blocked admission")
        else {
            panic!("attempts during the block must be rejected");
        };
        assert!(!newly_blocked);
        assert_eq!(retry_after, StdDuration::from_secs(19));

        let LoginAdmission::Allowed(permit) = limiter
            .admit(now + StdDuration::from_secs(23))
            .expect("post-block admission")
        else {
            panic!("attempt after the block must be admitted");
        };
        assert!(!permit.reaches_limit);
        limiter.succeeded().expect("successful login resets limit");
        let LoginAdmission::Allowed(permit) = limiter
            .admit(now + StdDuration::from_secs(24))
            .expect("post-success admission")
        else {
            panic!("attempt after success must be admitted");
        };
        assert!(!permit.reaches_limit);
    }
    #[tokio::test]
    async fn forms_reject_duplicates_unknown_fields_and_bad_numeric_types() {
        let req = Request::builder()
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(axum::body::Body::from(
                "csrf_token=fixture&enabled=1&unknown=bad",
            ))
            .expect("request");
        assert!(form(req, 1024, &["csrf_token", "enabled"]).await.is_err());
        let req = Request::builder()
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(axum::body::Body::from("csrf_token=first&csrf_token=second"))
            .expect("request");
        assert!(form(req, 1024, &["csrf_token"]).await.is_err());
        let f = Form(BTreeMap::from([("number".into(), "1.5".into())]));
        assert!(f.number("number", 1, 10, None).is_err());

        let req = Request::builder()
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(axum::body::Body::from("csrf_token=too-large"))
            .expect("request");
        let response = form(req, 8, &["csrf_token"])
            .await
            .err()
            .expect("size rejection")
            .into_response();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let body = to_bytes(response.into_body(), 1024).await.expect("body");
        assert!(String::from_utf8_lossy(&body).contains("8 bytes"));
    }

    #[test]
    fn admin_policy_json_rejects_ambiguous_object_keys() {
        for text in [
            r#"{"browser":{},"browser":{}}"#,
            r#"{"processing":{"threshold":0.25,"threshold":0.75}}"#,
            r#"{"processing":{"threshold":0.25,"\u0074hreshold":0.75}}"#,
            "[]",
            "{} {}",
        ] {
            let f = Form(BTreeMap::from([("policy".into(), text.into())]));
            assert!(f.json("policy", None).is_err());
        }
        let f = Form(BTreeMap::from([(
            "policy".into(),
            r#"{"processing":{"threshold":0.25}}"#.into(),
        )]));
        assert_eq!(
            f.json("policy", None).unwrap(),
            json!({"processing":{"threshold":0.25}})
        );
        assert_eq!(f.json("absent", Some("{}")).unwrap(), json!({}));
    }
}
