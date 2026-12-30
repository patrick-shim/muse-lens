//! How the owner gets into the screens. The pages and `/web/v1` ask here who holds a session,
//! and nobody else knows the password or the key of the sessions. Each way to prove who one is
//! has a method here, now only [`SignIn::password`], and ends in the same [`SignIn::open`].
mod addresses;
mod limiter;
mod password;
use crate::{HttpError, HttpResult};
pub use addresses::Addresses;
use axum::http::{HeaderMap, StatusCode, header};
use chrono::Utc;
use hmac::{Hmac, Mac};
pub(crate) use limiter::{LoginAdmission, LoginLimiter, retry_after_seconds};
use muselens_core::{
    Error,
    base::security::{self, LOGIN_CSRF_COOKIE, SESSION_COOKIE},
    services::control::{AdminSession, AdminSessions},
};
pub use password::AdminPassword;
use sha2::Sha256;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// How long a form for signing in can be sent.
pub(crate) const FORM_SECONDS: i64 = 900;

/// The one administrator.
pub struct Administrator {
    pub username: String,
    pub password: Arc<AdminPassword>,
    /// Signs what the browser gets.
    pub secret: Vec<u8>,
}
/// How long somebody stays signed in, and how often one may try.
pub struct Terms {
    pub session_hours: i64,
    pub remember_days: i64,
    pub attempts: u32,
    pub window: Duration,
    pub block: Duration,
}

pub struct SignIn {
    sessions: Arc<dyn AdminSessions>,
    who: Administrator,
    session: chrono::Duration,
    pub(crate) remember_days: i64,
    limiter: LoginLimiter,
}
/// Whoever holds an open session.
pub(crate) struct Holder {
    pub(crate) username: String,
    /// What the browser keeps.
    token: String,
    /// The session as the database knows it.
    pub(crate) session: String,
    /// What a change has to bring along.
    pub(crate) csrf: String,
}
/// What became of a password.
pub(crate) enum Attempt {
    /// The password that was right. The session belongs to it, also when it changes meanwhile.
    Proven(Arc<str>),
    Wrong,
    /// Too many were wrong. `now`: this one was the last that counted.
    Held {
        retry_after: Duration,
        now: bool,
    },
}

impl SignIn {
    pub fn new(
        sessions: Arc<dyn AdminSessions>,
        who: Administrator,
        terms: &Terms,
    ) -> Result<Self, Error> {
        Ok(Self {
            sessions,
            who,
            session: chrono::Duration::hours(terms.session_hours),
            remember_days: terms.remember_days,
            limiter: LoginLimiter::new(terms.attempts, terms.window, terms.block)?,
        })
    }

    pub(crate) async fn holder(&self, h: &HeaderMap) -> HttpResult<Holder> {
        let token = cookie(h, SESSION_COOKIE).ok_or_else(HttpError::redirect_login)?;
        let session = self.identity(&token, &self.who.password.now()?)?;
        let open = self
            .open_session(&session)
            .await?
            .ok_or_else(HttpError::redirect_login)?;
        Ok(Holder {
            username: open.username,
            csrf: security::csrf_for_session(&self.who.secret, &token),
            token,
            session,
        })
    }
    /// The form that signs in, for whoever has no session yet.
    pub(crate) fn form(&self) -> String {
        security::issue_login_csrf(&self.who.secret, Utc::now().timestamp())
    }
    pub(crate) fn is_our_form(&self, token: &str, h: &HeaderMap) -> bool {
        security::validate_login_csrf(
            &self.who.secret,
            token,
            &cookie(h, LOGIN_CSRF_COOKIE).unwrap_or_default(),
            Utc::now().timestamp(),
            FORM_SECONDS,
        )
    }
    pub(crate) fn password(&self, username: &str, password: &str) -> Result<Attempt, Error> {
        let permit = match self.limiter.admit(Instant::now())? {
            LoginAdmission::Allowed(permit) => permit,
            LoginAdmission::Blocked {
                retry_after,
                newly_blocked: now,
            } => return Ok(Attempt::Held { retry_after, now }),
        };
        let valid_username = security::constant_time_text(username, &self.who.username);
        let now = self.who.password.now()?;
        let valid_password = security::constant_time_text(password, &now);
        if valid_username & valid_password {
            self.limiter.succeeded()?;
            return Ok(Attempt::Proven(now));
        }
        let held = self.limiter.failed(permit, Instant::now())?;
        Ok(held.map_or(Attempt::Wrong, |retry_after| Attempt::Held {
            retry_after,
            now: true,
        }))
    }
    /// Begins a session for the administrator, who has proven it. What the browser keeps, and
    /// for how long.
    pub(crate) async fn open(
        &self,
        proven: &str,
        remember: bool,
    ) -> HttpResult<(String, chrono::Duration)> {
        let lasts = if remember {
            chrono::Duration::days(self.remember_days)
        } else {
            self.session
        };
        let token = security::random_token(32);
        let session = self.identity(&token, proven)?;
        self.sessions
            .create_admin_session(&self.who.username, &session, Utc::now() + lasts)
            .await?;
        Ok((token, lasts))
    }
    pub(crate) async fn close(&self, holder: &Holder) -> HttpResult<()> {
        Ok(self.sessions.revoke_admin_session(&holder.session).await?)
    }
    /// After this no session is open any more.
    pub(crate) async fn change_password(&self, holder: &Holder, password: &str) -> HttpResult<()> {
        self.who.password.change(password)?;
        tracing::info!(event = "admin_password_changed");
        // It holds already, so a database that is away does not make it a failure.
        if let Err(error) = self.sessions.admin_password_changed(&holder.username).await {
            tracing::warn!(event = "admin_password_not_recorded", error_type = %error.code);
        }
        Ok(())
    }
    /// Proves later that this holder was shown exactly these parts.
    pub(crate) fn shown(
        &self,
        holder: &Holder,
        purpose: &[u8],
        parts: &[&str],
    ) -> HttpResult<String> {
        let mut mac = self.mac()?;
        mac.update(purpose);
        for part in std::iter::once(&holder.token.as_str()).chain(parts) {
            mac.update(&(part.len() as u64).to_be_bytes());
            mac.update(part.as_bytes());
        }
        Ok(hex::encode(mac.finalize().into_bytes()))
    }

    fn mac(&self) -> HttpResult<Hmac<Sha256>> {
        Hmac::new_from_slice(&self.who.secret)
            .map_err(|_| Error::internal("The administration session key is invalid.").into())
    }
    /// The browser keeps only its random cookie. The database gets another name for the
    /// session, which changes with the password, so that a new one ends every session.
    fn identity(&self, token: &str, password: &str) -> HttpResult<String> {
        let mut mac = self.mac()?;
        mac.update(b"admin-session-repository-token-v1\0");
        for part in [self.who.username.as_str(), password] {
            mac.update(&(part.len() as u64).to_be_bytes());
            mac.update(part.as_bytes());
        }
        mac.update(token.as_bytes());
        Ok(hex::encode(mac.finalize().into_bytes()))
    }
    async fn open_session(&self, session: &str) -> HttpResult<Option<AdminSession>> {
        let Some(open) = self.sessions.admin_session(session).await? else {
            return Ok(None);
        };
        // Its name should already belong to this administrator alone. If it ever does not,
        // nobody gets in with it.
        if !security::constant_time_text(&open.username, &self.who.username) {
            self.sessions.revoke_admin_session(session).await?;
            return Ok(None);
        }
        Ok(Some(open))
    }
}
impl Holder {
    /// Whether a change came from a page of this session.
    pub(crate) fn proves(&self, csrf: &str) -> HttpResult<()> {
        if security::constant_time_text(csrf, &self.csrf) {
            Ok(())
        } else {
            Err(forbidden())
        }
    }
}

/// `None` also when there are several of this name.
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
pub(crate) fn forbidden() -> HttpError {
    HttpError::protocol(
        StatusCode::FORBIDDEN,
        "invalid_csrf",
        "The form expired or its origin is invalid. Reload the page.",
    )
}

#[cfg(test)]
pub(crate) mod tests;
