//! Where the server is. A one-time connection code names it, and the private enrollment file
//! of this computer keeps it.
use crate::base::error::{Error, Kind, Result};
use url::{Host, Url};

/// The address as `scheme://host[:port]`. The device key travels with every request, so plain
/// HTTP is for private addresses only.
pub fn parse(text: &str) -> Result<String> {
    let address = text.strip_suffix('/').unwrap_or(text);
    let invalid = || Error::new(Kind::Bootstrap);
    let url = Url::parse(address).map_err(|_| invalid())?;
    let near = match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_private() || ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_unique_local() || ip.is_loopback(),
        _ => false,
    };
    // Comparing with the origin refuses names, passwords, paths and queries. A program that
    // gets the host as an argument must not take it for an option.
    if !(url.scheme() == "https" || url.scheme() == "http" && near)
        || url.host_str().is_none_or(|host| host.starts_with('-'))
        || url.origin().ascii_serialization() != address
    {
        return Err(invalid());
    }
    Ok(address.to_owned())
}

/// The address as somebody typed it, or copied it from a browser: with the path of a screen,
/// or without `http://`.
pub fn typed(text: &str) -> Result<String> {
    let text = text.trim();
    let address = if text.contains("://") {
        text.to_owned()
    } else {
        format!("http://{text}")
    };
    let url = Url::parse(&address).map_err(|_| Error::new(Kind::ConnectionCode))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::new(Kind::ConnectionCode));
    }
    parse(&url.origin().ascii_serialization()).map_err(|_| Error::new(Kind::ConnectionCode))
}

/// What the server screen shows: `http://192.168.0.10:8081#igenroll1.…`.
pub struct ConnectionCode<'a> {
    pub server: String,
    pub secret: &'a str,
}
impl<'a> ConnectionCode<'a> {
    pub fn parse(text: &'a str) -> Result<Self> {
        let invalid = || Error::new(Kind::ConnectionCode);
        let (server, secret) = text.split_once('#').ok_or_else(invalid)?;
        Ok(Self {
            server: parse(server).map_err(|_| invalid())?,
            secret,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_plain_private_or_encrypted_origin_is_an_address() {
        for good in [
            "http://192.168.0.10:8081",
            "http://10.0.0.2",
            "http://127.0.0.1:18000",
            "http://[::1]:8081",
            "https://photos.example.com",
        ] {
            assert_eq!(parse(good).unwrap(), good);
            assert_eq!(parse(&format!("{good}/")).unwrap(), good);
        }
        for bad in [
            "",
            "192.168.0.10:8081",
            "http://photos.example.com",
            "http://203.0.113.5:8081",
            "http://192.168.0.10:8081/api",
            "http://192.168.0.10:8081//",
            "http://192.168.0.10:8081?x",
            "http://user:secret@192.168.0.10:8081",
            "http://192.168.0.10:80",
            "ftp://192.168.0.10",
            "file:///tmp",
            "https://-oproxycommand=touch",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn an_address_is_taken_as_people_write_it() {
        for text in [
            "http://192.168.0.10:8081",
            "192.168.0.10:8081",
            " http://192.168.0.10:8081/app/computers ",
            "http://192.168.0.10:8081/login?next=/app",
        ] {
            assert_eq!(typed(text).unwrap(), "http://192.168.0.10:8081", "{text}");
        }
        assert_eq!(
            typed("http://192.168.0.10:80/").unwrap(),
            "http://192.168.0.10"
        );
        assert_eq!(
            typed("https://photos.example.com/app").unwrap(),
            "https://photos.example.com"
        );
        for bad in [
            "",
            "my server",
            "photos.example.com",
            "http://203.0.113.5:8081",
            "http://user:secret@192.168.0.10:8081",
            "file:///tmp",
        ] {
            assert_eq!(typed(bad).unwrap_err().kind, Kind::ConnectionCode, "{bad}");
        }
    }
    #[test]
    fn a_connection_code_names_its_server() {
        let code = ConnectionCode::parse("http://192.168.0.10:8081#igenroll1.fixture").unwrap();
        assert_eq!(code.server, "http://192.168.0.10:8081");
        assert_eq!(code.secret, "igenroll1.fixture");
        assert!(ConnectionCode::parse("igenroll1.fixture").is_err());
        assert!(ConnectionCode::parse("http://photos.example.com#igenroll1.fixture").is_err());
    }
}
