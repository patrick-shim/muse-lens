//! The addresses of Instagram that the app knows. No other file spells them out.
use crate::base::error::{Error, Kind, Result};

pub const ORIGIN: &str = "https://www.instagram.com";
/// Every page is opened at the first. A link may leave out the `www`.
pub const HOSTS: [&str; 2] = ["www.instagram.com", "instagram.com"];
/// The photos come from these and from what is below them.
pub const PHOTO_HOSTS: [&str; 2] = ["cdninstagram.com", "fbcdn.net"];

pub fn profile(name: &str) -> String {
    format!("{ORIGIN}/{name}/")
}
pub fn post(shortcode: &str) -> String {
    format!("{ORIGIN}/p/{shortcode}/")
}

/// Whether Instagram shows lists, posts or its front page at this path. Whatever else it may open
/// instead of what was asked for is not for the app to go past, whatever its name.
pub fn shows_content(path: &str) -> bool {
    const POSTS: [&str; 4] = ["p", "reel", "reels", "tv"];
    match path.trim_matches('/').split('/').collect::<Vec<_>>()[..] {
        // The front page, or what most likely is a profile.
        [_] => true,
        [first, _] if POSTS.contains(&first) => true,
        [_, "reels" | "tagged" | "saved"] => true,
        [_, kind, _] if POSTS.contains(&kind) => true,
        // Asks after a login whether to remember it, and holds nothing up.
        ["accounts", "onetap"] => true,
        _ => false,
    }
}

/// Pages that Instagram opens now and then in place of another, and that hold nothing up.
pub fn passes_by(path: &str) -> bool {
    matches!(path.trim_matches('/'), "" | "accounts/onetap")
}

/// The address of a profile or a post in its one form, from what a link or the page says.
pub fn canonical_url(raw: &str, observed: bool) -> Result<String> {
    if raw.len() > 4096
        || raw
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
        || raw.contains('\\')
    {
        return Err(Error::new(Kind::Navigation));
    }
    let url = url::Url::parse(raw).map_err(|_| Error::new(Kind::Navigation))?;
    if url.scheme() != "https"
        || !url.host_str().is_some_and(|host| HOSTS.contains(&host))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
        || (!observed && (url.query().is_some() || url.fragment().is_some()))
    {
        return Err(Error::new(Kind::Navigation));
    }
    // URL parsing normalizes dot segments. Verify the original path before trusting that normalization.
    let authority = raw
        .find("://")
        .ok_or_else(|| Error::new(Kind::Navigation))?
        + 3;
    let authority_end = raw[authority..]
        .find(['/', '?', '#'])
        .map_or(raw.len(), |index| authority + index);
    let path_end = raw[authority_end..]
        .find(['?', '#'])
        .map_or(raw.len(), |index| authority_end + index);
    let path = &raw[authority_end..path_end];
    if path != url.path() || !path.starts_with('/') || path.contains("//") {
        return Err(Error::new(Kind::Navigation));
    }
    let path = path
        .strip_prefix('/')
        .ok_or_else(|| Error::new(Kind::Navigation))?;
    let path = path.strip_suffix('/').unwrap_or(path);
    let parts = path.split('/').collect::<Vec<_>>();
    if parts.len() == 1 && muselens_core::names::profiles::normalize_username(parts[0]).is_ok() {
        return Ok(profile(&parts[0].to_ascii_lowercase()));
    }
    if parts.len() == 2
        && matches!(parts[0], "p" | "reel" | "tv")
        && !parts[1].is_empty()
        && parts[1].len() <= 64
        && parts[1]
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    {
        return Ok(post(parts[1]));
    }
    Err(Error::new(Kind::Navigation))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_nobody_has_named_is_not_one_with_posts() {
        for path in [
            "/",
            "",
            "/some.one/",
            "/some.one/reels/",
            "/some.one/tagged/",
            "/p/Ab_-1/",
            "/reel/Ab_-1/",
            "/some.one/p/Ab_-1/",
            "/accounts/onetap/",
        ] {
            assert!(shows_content(path), "{path}");
        }
        for path in [
            "/challenge/action/",
            "/auth_platform/codeentry/",
            "/auth_platform/recaptcha/",
            "/accounts/suspended/",
            "/accounts/disabled/",
            "/consent/flow/",
            "/terms/unblock/",
            "/some/new/step/",
            "/never/seen/",
            "/a/b/c/d/",
        ] {
            assert!(!shows_content(path), "{path}");
        }
    }
}
