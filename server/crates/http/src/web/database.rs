//! Database-independent setup. Authorization grants no business administration.
use super::database_service::{self, DatabaseInput, DatabaseState};
use super::*;
use crate::sign_in::AdminPassword;
use muselens_core::setup::settings::ProfileProcessSettings;
use muselens_postgres::base::connection::read_protected_text;

const PATH: &str = "/storage/database";
const CSRF_COOKIE: &str = "muselens_database_csrf";
const AUTH_COOKIE: &str = "muselens_database_auth";
const LIFETIME: i64 = 900;

#[derive(Clone)]
pub(crate) struct Setup {
    settings: Arc<ProfileProcessSettings>,
    password: Arc<AdminPassword>,
    secret: Arc<Vec<u8>>,
    limiter: Arc<LoginLimiter>,
    templates: Arc<Environment<'static>>,
}
/// The keys of this page. They change with the password, which ends what was open before.
struct Keys {
    csrf: Vec<u8>,
    auth: Vec<u8>,
    proof: Vec<u8>,
}
impl Setup {
    fn keys(&self) -> muselens_core::Result<Keys> {
        let (username, password) = (&self.settings.admin_username, self.password.now()?);
        let derive = |domain: &[u8]| {
            let mut mac =
                Hmac::<Sha256>::new_from_slice(&self.secret).expect("HMAC accepts any key length");
            mac.update(domain);
            mac.update(&(username.len() as u64).to_be_bytes());
            mac.update(username.as_bytes());
            mac.update(password.as_bytes());
            mac.finalize().into_bytes().to_vec()
        };
        Ok(Keys {
            csrf: derive(b"database-csrf-v1\0"),
            auth: derive(b"database-auth-v1\0"),
            proof: derive(b"database-preview-v1\0"),
        })
    }
}
pub(crate) fn router(
    settings: &ProfileProcessSettings,
    password: Arc<AdminPassword>,
) -> muselens_core::Result<Router> {
    let secret = read_protected_text(&settings.session_secret_file, 32, 4096)?;
    let mut templates = super::templates()?;
    templates
        .add_template(
            "database.html",
            include_str!("../../templates/database.html"),
        )
        .map_err(|_| Error::internal("Database setup page is unavailable."))?;
    let state = Setup {
        settings: Arc::new(settings.clone()),
        password,
        secret: Arc::new(secret.into_bytes()),
        limiter: Arc::new(LoginLimiter::new(
            settings.login_attempt_limit,
            StdDuration::from_secs(u64::from(settings.login_window_seconds)),
            StdDuration::from_secs(u64::from(settings.login_block_seconds)),
        )?),
        templates: Arc::new(templates),
    };
    Ok(routes().with_state(state))
}
/// Database setup, which opens without a database.
pub(crate) fn routes() -> Routes<Setup> {
    Routes::new().get(PATH, page).post(PATH, action)
}
fn allowed_origin(settings: &ProfileProcessSettings, h: &HeaderMap) -> bool {
    let origins = h.get_all(header::ORIGIN).iter().collect::<Vec<_>>();
    let referers = h.get_all(header::REFERER).iter().collect::<Vec<_>>();
    if origins.len() > 1 || referers.len() > 1 {
        return false;
    }
    if let Some(origin) = origins.first() {
        return origin
            .to_str()
            .is_ok_and(|o| o == settings.admin_public_url);
    }
    referers
        .first()
        .and_then(|r| r.to_str().ok())
        .and_then(|r| url::Url::parse(r).ok())
        .is_some_and(|r| r.origin().ascii_serialization() == settings.admin_public_url)
}
fn secure_cookie(s: &Setup, h: &HeaderMap) -> bool {
    url::Url::parse(&s.settings.admin_public_url)
        .ok()
        .and_then(|u| boundary::authority(&u).ok())
        .is_some_and(|authority| {
            h.get(header::HOST).and_then(|v| v.to_str().ok()) == Some(authority.as_str())
        })
}
fn authorized(s: &Setup, h: &HeaderMap, now: i64) -> bool {
    cookie(h, AUTH_COOKIE).is_some_and(|token| {
        s.keys().is_ok_and(|keys| {
            security::validate_login_csrf(&keys.auth, &token, &token, now, LIFETIME)
        })
    })
}
fn proof(key: &[u8], input: &DatabaseInput, timestamp: i64) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(b"empty-database-review-v1\0");
    for value in [
        timestamp.to_string(),
        input.host.clone(),
        input.port.to_string(),
        input.runtime_password.clone(),
    ] {
        mac.update(&(value.len() as u64).to_be_bytes());
        mac.update(value.as_bytes());
    }
    format!("{timestamp}.{}", hex::encode(mac.finalize().into_bytes()))
}
fn valid_proof(key: &[u8], input: &DatabaseInput, submitted: &str, now: i64) -> bool {
    let Some((stamp, _)) = submitted.split_once('.') else {
        return false;
    };
    let Ok(stamp) = stamp.parse::<i64>() else {
        return false;
    };
    stamp <= now
        && now.saturating_sub(stamp) <= LIFETIME
        && security::constant_time_text(submitted, &proof(key, input, stamp))
}
fn render_page(
    s: &Setup,
    h: &HeaderMap,
    authenticated: bool,
    mut context: Value,
    status: StatusCode,
) -> HttpResult<Response> {
    let csrf = security::issue_login_csrf(&s.keys()?.csrf, Utc::now().timestamp());
    let data = context.as_object_mut().ok_or_else(invalid)?;
    data.insert("title".into(), json!("Database setup"));
    data.insert("csrf".into(), json!(csrf));
    data.insert("authenticated".into(), json!(authenticated));
    if authenticated {
        data.insert("active_host".into(), json!(s.settings.database.host));
        data.insert(
            "active_database".into(),
            json!(s.settings.database.database),
        );
        data.insert("active_port".into(), json!(s.settings.database.port));
        data.insert("admin_username".into(), json!(s.settings.admin_username));
        match database_service::pending(&s.settings) {
            Ok(Some((host, port))) => {
                data.insert("pending_host".into(), json!(host));
                data.insert("pending_port".into(), json!(port));
            }
            Ok(None) => {}
            Err(_) => {
                data.insert("pending_unavailable".into(), json!(true));
            }
        }
    }
    let mut response = if boundary::wants_data(h) {
        (status, Json(context)).into_response()
    } else {
        let html = s
            .templates
            .get_template("database.html")
            .and_then(|t| t.render(template_value(&context)))
            .map_err(|_| Error::internal("Database setup page is unavailable."))?;
        (status, Html(html)).into_response()
    };
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        "no-store".parse().expect("static header"),
    );
    set_cookie(
        &mut response,
        CSRF_COOKIE,
        &csrf,
        PATH,
        LIFETIME,
        secure_cookie(s, h),
    )?;
    Ok(response)
}
async fn page(State(s): State<Setup>, request: Request) -> HttpResult<Response> {
    let h = request.headers();
    if !secure_cookie(&s, h) {
        return Err(forbidden());
    }
    render_page(
        &s,
        h,
        authorized(&s, h, Utc::now().timestamp()),
        json!({}),
        StatusCode::OK,
    )
}
async fn action(State(s): State<Setup>, request: Request) -> HttpResult<Response> {
    let h = request.headers().clone();
    if !secure_cookie(&s, &h) || !allowed_origin(&s.settings, &h) {
        return Err(forbidden());
    }
    let f = form(
        request,
        s.settings.max_json_bytes,
        &[
            "csrf_token",
            "username",
            "password",
            "action",
            "host",
            "port",
            "runtime_password",
            "migration_password",
            "review_proof",
            "confirm",
        ],
    )
    .await?;
    let now = Utc::now().timestamp();
    let keys = s.keys()?;
    if !security::validate_login_csrf(
        &keys.csrf,
        f.required("csrf_token", 512)?,
        &cookie(&h, CSRF_COOKIE).unwrap_or_default(),
        now,
        LIFETIME,
    ) {
        return Err(forbidden());
    }
    let permit = match s.limiter.admit(Instant::now())? {
        LoginAdmission::Allowed(p) => p,
        LoginAdmission::Blocked { retry_after, .. } => {
            let mut r = render_page(
                &s,
                &h,
                false,
                json!({"message":"Too many attempts. Try again later."}),
                StatusCode::TOO_MANY_REQUESTS,
            )?;
            r.headers_mut().insert(
                header::RETRY_AFTER,
                retry_after_seconds(retry_after)
                    .to_string()
                    .parse()
                    .map_err(|_| invalid())?,
            );
            return Ok(r);
        }
    };
    let valid_user =
        security::constant_time_text(f.required("username", 128)?, &s.settings.admin_username);
    let valid_password =
        security::constant_time_text(f.required("password", 4096)?, &s.password.now()?);
    if !(valid_user & valid_password) {
        s.limiter.failed(permit, Instant::now())?;
        return render_page(
            &s,
            &h,
            false,
            json!({"message":"Invalid administrator credentials."}),
            StatusCode::UNAUTHORIZED,
        );
    }
    s.limiter.succeeded()?;
    let operation = f.required("action", 32)?;
    let mut context = json!({});
    if operation != "authorize" {
        let input = DatabaseInput {
            host: f.required("host", 253)?.to_owned(),
            port: f.number("port", 1, 65535, None)? as u16,
            runtime_password: f.optional("runtime_password", 4096)?.to_owned(),
        };
        context["host"] = json!(input.host);
        context["port"] = json!(input.port);
        let result = match operation {
            "check" => database_service::check(&s.settings, &input)
                .await
                .map(|r| (r.state, false)),
            "save" => database_service::save(&s.settings, &input)
                .await
                .map(|()| (DatabaseState::Current, true)),
            "initialize" => {
                if f.optional("confirm", 16)? != "initialize"
                    || !valid_proof(&keys.proof, &input, f.required("review_proof", 256)?, now)
                {
                    return Err(forbidden());
                }
                database_service::initialize(
                    &s.settings,
                    &input,
                    f.required("migration_password", 4096)?,
                )
                .await
                .map(|r| (r.state, false))
            }
            _ => return Err(invalid()),
        };
        match result {
            Ok((state, saved)) => {
                context["result"] = json!(match state {
                    _ if saved => "saved",
                    DatabaseState::Empty => "empty",
                    DatabaseState::Current => "current",
                    DatabaseState::Incompatible => "incompatible",
                    DatabaseState::Denied => "denied",
                });
                context["message"] = json!(if saved {
                    "Verified settings saved as pending. Activation requires an idle coordinated service restart; active services are unchanged."
                } else {
                    match state {
                        DatabaseState::Empty => {
                            "Empty database verified. Review the destination below before initialization."
                        }
                        DatabaseState::Current => {
                            "Current eighteen-table database and runtime access verified. You may save these settings for a coordinated restart."
                        }
                        DatabaseState::Incompatible => {
                            "Initialization refused: the database is nonempty or its schema is incompatible. Existing data is preserved."
                        }
                        DatabaseState::Denied => {
                            "Connection or role verification failed. Check credentials, CA trust, destination and permissions."
                        }
                    }
                });
                if matches!(state, DatabaseState::Empty) && !saved {
                    context["review_proof"] = json!(proof(&keys.proof, &input, now));
                }
            }
            Err(_) => {
                context["result"] = json!("failed");
                context["message"] = json!(
                    "The operation could not be completed. Check the destination, credentials, TLS trust and required permissions. Existing settings and data are preserved."
                )
            }
        }
    }
    let mut r = render_page(&s, &h, true, context, StatusCode::OK)?;
    let token = security::issue_login_csrf(&keys.auth, now);
    set_cookie(
        &mut r,
        AUTH_COOKIE,
        &token,
        PATH,
        LIFETIME,
        secure_cookie(&s, &h),
    )?;
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> Setup {
        let settings = ProfileProcessSettings {
            database: muselens_core::setup::settings::DatabaseProcessSettings {
                dsn_file: "/nonexistent/muselens-test-runtime".into(),
                ca_file: "/nonexistent/muselens-test-ca".into(),
                host: "private-database.invalid".into(),
                port: 5432,
                database: "muselens_db".into(),
                statement_timeout_ms: 1000,
                lock_timeout_ms: 1000,
            },
            admin_password_file: "/nonexistent/muselens-test-admin".into(),
            admin_password_chosen_file: None,
            session_secret_file: "/nonexistent/muselens-test-session".into(),
            admin_username: "fixture-admin".into(),
            updates: None,
            archive: None,
            thumbnails: std::path::PathBuf::new(),
            thumbnails_limit: 0,
            staging_root: "staging".into(),
            archive_root: None,
            base_url: "http://127.0.0.1:8081".into(),
            admin_public_url: "https://admin.invalid".into(),
            bind_address: "127.0.0.1".into(),
            port: 8001,
            session_hours: 1,
            remember_session_days: 1,
            max_json_bytes: 65536,
            log_level: "info".into(),
            request_timeout_seconds: 30,
            login_attempt_limit: 3,
            login_window_seconds: 60,
            login_block_seconds: 60,
        };
        let mut templates = super::super::templates().unwrap();
        templates
            .add_template(
                "database.html",
                include_str!("../../templates/database.html"),
            )
            .unwrap();
        Setup {
            settings: Arc::new(settings),
            password: AdminPassword::fixed("fixture-admin-secret", None),
            secret: Arc::new(vec![1; 32]),
            limiter: Arc::new(
                LoginLimiter::new(3, StdDuration::from_secs(60), StdDuration::from_secs(60))
                    .unwrap(),
            ),
            templates: Arc::new(templates),
        }
    }
    #[test]
    fn setup_authorization_expires_and_is_separate_from_csrf() {
        let s = setup();
        let mut h = HeaderMap::new();
        let csrf = security::issue_login_csrf(&s.keys().unwrap().csrf, 1000);
        h.insert(
            header::COOKIE,
            format!("{AUTH_COOKIE}={csrf}").parse().unwrap(),
        );
        assert!(!authorized(&s, &h, 1001));
        let token = security::issue_login_csrf(&s.keys().unwrap().auth, 1000);
        h.insert(
            header::COOKIE,
            format!("{AUTH_COOKIE}={token}").parse().unwrap(),
        );
        assert!(authorized(&s, &h, 1001));
        assert!(!authorized(&s, &h, 1901));
        // Another password ends it.
        let after = Setup {
            password: AdminPassword::fixed("another-admin-secret", None),
            ..s
        };
        assert!(!authorized(&after, &h, 1001));
    }
    #[test]
    fn setup_rejects_missing_duplicate_and_foreign_origins() {
        let s = setup();
        let mut h = HeaderMap::new();
        assert!(!allowed_origin(&s.settings, &h));
        h.insert(header::ORIGIN, s.settings.base_url.parse().unwrap());
        assert!(!allowed_origin(&s.settings, &h));
        h.insert(header::ORIGIN, "https://foreign.invalid".parse().unwrap());
        assert!(!allowed_origin(&s.settings, &h));
        h.insert(header::ORIGIN, "https://admin.invalid".parse().unwrap());
        assert!(allowed_origin(&s.settings, &h));
        h.append(header::ORIGIN, "https://admin.invalid".parse().unwrap());
        assert!(!allowed_origin(&s.settings, &h));
    }
    #[test]
    fn initialization_review_binds_destination_credentials_and_expiry() {
        let s = setup();
        let mut input = DatabaseInput {
            host: "database.invalid".into(),
            port: 5432,
            runtime_password: "private-runtime-secret".into(),
        };
        let token = proof(&s.keys().unwrap().proof, &input, 1000);
        assert!(!token.contains("private-runtime-secret"));
        assert!(valid_proof(&s.keys().unwrap().proof, &input, &token, 1001));
        assert!(!valid_proof(&s.keys().unwrap().proof, &input, &token, 1901));
        input.host = "another.invalid".into();
        assert!(!valid_proof(&s.keys().unwrap().proof, &input, &token, 1001));
        input.host = "database.invalid".into();
        input.port = 5433;
        assert!(!valid_proof(&s.keys().unwrap().proof, &input, &token, 1001));
        input.port = 5432;
        input.runtime_password.clear();
        assert!(!valid_proof(&s.keys().unwrap().proof, &input, &token, 1001));
    }
    #[tokio::test]
    async fn anonymous_page_has_no_database_details_or_secrets() {
        let s = setup();
        let private = Request::builder()
            .uri(PATH)
            .header(header::HOST, "127.0.0.1:8081")
            .body(axum::body::Body::empty())
            .unwrap();
        assert!(page(State(s.clone()), private).await.is_err());
        let response = page(
            State(s),
            Request::builder()
                .uri(PATH)
                .header(header::HOST, "admin.invalid")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let text = String::from_utf8(
            to_bytes(response.into_body(), 65536)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(text.contains("Administrator verification"));
        for secret in [
            "private-database.invalid",
            "fixture-admin-secret",
            "fixture-admin",
            "name=\"runtime_password\"",
        ] {
            assert!(!text.contains(secret));
        }
    }
    #[tokio::test]
    async fn bad_credentials_never_reflect_posted_values() {
        let s = setup();
        let token = security::issue_login_csrf(&s.keys().unwrap().csrf, Utc::now().timestamp());
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("csrf_token", token.as_str()),
                ("username", "fixture-admin"),
                ("password", "posted-private-password"),
                ("action", "check"),
                ("host", "posted-private-host.invalid"),
                ("runtime_password", "posted-runtime-secret"),
            ])
            .finish();
        let request = Request::builder()
            .method("POST")
            .uri(PATH)
            .header(header::HOST, "admin.invalid")
            .header(header::ORIGIN, "https://admin.invalid")
            .header(header::COOKIE, format!("{CSRF_COOKIE}={token}"))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(axum::body::Body::from(body))
            .unwrap();
        let response = action(State(s), request).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let text = String::from_utf8(
            to_bytes(response.into_body(), 65536)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        for value in [
            "posted-private-password",
            "posted-private-host.invalid",
            "posted-runtime-secret",
        ] {
            assert!(!text.contains(value));
        }
    }
    #[test]
    fn setup_attempts_are_bounded() {
        let s = setup();
        for _ in 0..3 {
            let LoginAdmission::Allowed(permit) = s.limiter.admit(Instant::now()).unwrap() else {
                panic!("fixture attempt");
            };
            s.limiter.failed(permit, Instant::now()).unwrap();
        }
        assert!(matches!(
            s.limiter.admit(Instant::now()).unwrap(),
            LoginAdmission::Blocked { .. }
        ));
    }
}
