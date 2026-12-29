//! The addresses under which the server is reached: the one at home, and the one that a proxy
//! serves to the outside.
use super::forbidden;
use crate::{HttpResult, boundary};
use axum::http::{HeaderMap, header};
use url::Url;

#[derive(Clone, Debug)]
pub struct Addresses {
    pub home: String,
    pub outside: Option<String>,
}
impl Addresses {
    /// A change that a page of another place sent for the owner is refused.
    pub(crate) fn same_origin(&self, h: &HeaderMap) -> HttpResult<()> {
        let ours = |origin: &str| origin == self.home || self.outside.as_deref() == Some(origin);
        let origin = if let Some(origin) = h.get(header::ORIGIN) {
            origin.to_str().map_err(|_| forbidden())?.to_owned()
        } else if let Some(referer) = h.get(header::REFERER) {
            let page = referer.to_str().map_err(|_| forbidden())?;
            let page = Url::parse(page).map_err(|_| forbidden())?;
            page.origin().ascii_serialization()
        } else {
            return Ok(());
        };
        if ours(&origin) {
            Ok(())
        } else {
            Err(forbidden())
        }
    }
    /// Whether this request came to an address that is encrypted, so that its cookies never
    /// travel in the open.
    pub(crate) fn encrypted(&self, h: &HeaderMap) -> bool {
        std::iter::once(&self.home)
            .chain(&self.outside)
            .any(|address| address.starts_with("https://") && asked(address, h))
    }
    pub(crate) fn at_home(&self, h: &HeaderMap) -> bool {
        asked(&self.home, h)
    }
}
fn asked(address: &str, h: &HeaderMap) -> bool {
    let host = h.get(header::HOST).and_then(|host| host.to_str().ok());
    let ours = Url::parse(address)
        .ok()
        .and_then(|url| boundary::authority(&url).ok());
    host.is_some() && host == ours.as_deref()
}
