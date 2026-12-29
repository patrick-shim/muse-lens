//! What the pages add to a session: the cookies, and the fields of their forms.
use super::*;

pub(super) struct Admin {
    pub(super) holder: Holder,
    /// The caller asked for the facts of the page, not for the page.
    pub(super) data: bool,
}
impl std::ops::Deref for Admin {
    type Target = Holder;
    fn deref(&self) -> &Holder {
        &self.holder
    }
}
pub(super) async fn admin(s: &WebState, h: &HeaderMap) -> HttpResult<Admin> {
    Ok(Admin {
        holder: s.sign_in.holder(h).await?,
        data: boundary::wants_data(h),
    })
}
pub(super) fn csrf(s: &WebState, a: &Admin, h: &HeaderMap, f: &Form) -> HttpResult<()> {
    s.addresses.same_origin(h)?;
    a.proves(f.required("csrf_token", 512)?)
}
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
pub(super) fn origin_bound_csrf(
    s: &WebState,
    a: &Admin,
    h: &HeaderMap,
    f: &Form,
) -> HttpResult<()> {
    let origins = h.get_all(header::ORIGIN).iter().count();
    let referers = h.get_all(header::REFERER).iter().count();
    if (origins == 0 && referers == 0) || origins > 1 || referers > 1 {
        return Err(forbidden());
    }
    csrf(s, a, h, f)
}
