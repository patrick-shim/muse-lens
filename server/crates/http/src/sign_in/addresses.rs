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
    /// The outside address opens everything that the one at home does.
    pub all_outside: bool,
}
impl Addresses {
    /// A change that a page of another place sent for the owner is refused.
    pub(crate) fn same_origin(&self, h: &HeaderMap) -> HttpResult<()> {
        let ours = |origin: &str| {
            origin == self.home
                || self.outside.as_deref() == Some(origin)
                || self.is_home_encrypted(origin)
        };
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
    /// travel in the open. The home address takes both on one port, and only the page that sent
    /// the request says which it was. A browser names that page with every change.
    pub(crate) fn encrypted(&self, h: &HeaderMap) -> bool {
        let page = h.get(header::ORIGIN).and_then(|page| page.to_str().ok());
        std::iter::once(&self.home)
            .chain(&self.outside)
            .any(|address| address.starts_with("https://") && asked(address, h))
            || (self.at_home(h) && page.is_some_and(|page| self.is_home_encrypted(page)))
    }
    /// Whether this is the home address with encryption, on the same port: 80 when it names none.
    fn is_home_encrypted(&self, origin: &str) -> bool {
        let Ok(home) = Url::parse(&self.home) else {
            return false;
        };
        let Some((host, port)) = home.host_str().zip(home.port_or_known_default()) else {
            return false;
        };
        home.scheme() == "http" && origin == format!("https://{host}:{port}")
    }
    /// Whether this request may see everything, such as the photos and the settings.
    pub(crate) fn opens_all(&self, h: &HeaderMap) -> bool {
        self.all_outside || self.at_home(h)
    }
    fn at_home(&self, h: &HeaderMap) -> bool {
        asked(&self.home, h)
    }
}
fn asked(address: &str, h: &HeaderMap) -> bool {
    let host = h.get(header::HOST).and_then(|host| host.to_str().ok());
    let ours = Url::parse(address)
        .ok()
        .and_then(|url| boundary::authorities(&url).ok())
        .unwrap_or_default();
    host.is_some_and(|host| ours.iter().any(|our| our == host))
}
