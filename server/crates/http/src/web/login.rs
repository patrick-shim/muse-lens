//! Signing in and out.
use super::*;
use muselens_language::{phrase, say, spoken};

/// A search in the gallery may be long.
const LONGEST_RETURN: usize = 1024;

/// The screens that signing in can lead back to. Anything else leads to the overview, so
/// a link cannot send the owner to another place. What the screen showed comes after `?`,
/// and is kept only as a browser writes it.
pub(super) fn return_to(asked: Option<&str>) -> Option<&str> {
    let asked = asked.filter(|asked| asked.len() <= LONGEST_RETURN)?;
    let (path, shown) = asked.split_once('?').unwrap_or((asked, ""));
    let written = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~%=&+*".contains(&byte);
    let is_screen = [
        "/app",
        "/app/cleanup",
        "/app/computers",
        "/app/gallery",
        "/app/profiles",
        "/app/progress",
        "/app/settings",
    ]
    .contains(&path);
    (is_screen && shown.bytes().all(written)).then_some(asked)
}
/// What the page of the login says besides its title.
pub(super) fn words(remember_days: i64) -> Value {
    json!({
        "skip":phrase("Go to the content"),
        "about":phrase("See profiles, progress and saved photos."),
        "username":phrase("User name"),
        "password":phrase("Password"),
        "remember":say!("Stay signed in on this browser for {count} day|Stay signed in on this browser for {count} days",count=remember_days)
    })
}
fn login_form(
    s: &WebState,
    headers: &HeaderMap,
    next: Option<&str>,
    error: Option<&str>,
    status: StatusCode,
    retry_after: Option<StdDuration>,
) -> HttpResult<Response> {
    let token = s.sign_in.form();
    let mut response = render(
        s,
        "login.html",
        json!({
            "title":phrase("Sign in"),
            "lang":spoken().name(),
            "words":words(s.sign_in.remember_days),
            "error":error.unwrap_or_default(),
            "login_csrf":token,
            "next":next
        }),
        None,
        status,
    )?;
    set_cookie(
        &mut response,
        LOGIN_CSRF_COOKIE,
        &token,
        "/login",
        FORM_SECONDS,
        s.addresses.encrypted(headers),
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
            event = "admin_login_rate_limited",
            retry_delay_seconds = retry_after_seconds(retry_after),
            "Administration login attempts temporarily limited"
        );
    }
    login_form(
        s,
        headers,
        next,
        Some(phrase(
            "Too many attempts to sign in. Try again in a moment.",
        )),
        StatusCode::TOO_MANY_REQUESTS,
        Some(retry_after),
    )
}
pub(super) async fn login_page(
    State(s): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let asked = url::form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes())
        .find(|(key, _)| key == "next")
        .map(|(_, value)| value.into_owned());
    let next = return_to(asked.as_deref());
    match s.sign_in.holder(request.headers()).await {
        Ok(_) => return Ok(Redirect::to(next.unwrap_or("/")).into_response()),
        Err(error) if error.status == StatusCode::SEE_OTHER => (),
        Err(error) => return Err(error),
    }
    login_form(&s, request.headers(), next, None, StatusCode::OK, None)
}
pub(super) async fn login(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let headers = request.headers().clone();
    s.addresses.same_origin(&headers)?;
    let f = form(
        request,
        s.max_json_bytes,
        &["username", "password", "csrf_token", "remember_me", "next"],
    )
    .await?;
    let next = return_to(f.required("next", LONGEST_RETURN).ok());
    let token = f.required("csrf_token", 512)?;
    if !s.sign_in.is_our_form(token, &headers) {
        return Err(forbidden());
    }
    let username = f.required("username", 128)?;
    let password = f.required("password", 4096)?;
    let proven = match s.sign_in.password(username, password)? {
        Attempt::Proven(proven) => proven,
        Attempt::Held { retry_after, now } => {
            return login_rate_limited(&s, &headers, next, retry_after, now);
        }
        Attempt::Wrong => {
            return login_form(
                &s,
                &headers,
                next,
                Some(phrase("The user name or the password is not right.")),
                StatusCode::UNAUTHORIZED,
                None,
            );
        }
    };
    let remember = f.boolean("remember_me")?;
    let (token, lasts) = s.sign_in.open(&proven, remember).await?;
    let is_secure = s.addresses.encrypted(&headers);
    let mut r = Redirect::to(next.unwrap_or("/")).into_response();
    set_cookie(
        &mut r,
        SESSION_COOKIE,
        &token,
        "/",
        lasts.num_seconds(),
        is_secure,
    )?;
    set_cookie(&mut r, LOGIN_CSRF_COOKIE, "", "/login", 0, is_secure)?;
    Ok(r)
}
pub(super) async fn logout(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(request, s.max_json_bytes, &["csrf_token"]).await?;
    csrf(&s, &a, &h, &f)?;
    s.sign_in.close(&a).await?;
    let mut r = Redirect::to("/login").into_response();
    set_cookie(
        &mut r,
        SESSION_COOKIE,
        "",
        "/",
        0,
        s.addresses.encrypted(&h),
    )?;
    Ok(r)
}
