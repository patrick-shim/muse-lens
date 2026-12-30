//! The cookies that the pages keep in the browser.
use super::*;

pub(super) fn set_cookie(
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
