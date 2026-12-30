//! One value of the operator settings at a time: read exactly, or refused without telling it.
use super::*;
use muselens_core::PRODUCT_REPOSITORY;

/// Where the releases of this product are, unless the settings of the server name another place.
fn product_releases() -> String {
    format!("https://api.github.com/repos/{PRODUCT_REPOSITORY}")
}

pub fn parse_environment(payload: &[u8]) -> Result<BTreeMap<String, String>> {
    let text = std::str::from_utf8(payload)
        .map_err(|_| Error::invalid("The operator environment must contain UTF-8 text."))?;
    let mut values = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| {
            Error::invalid("The operator environment must use literal KEY=VALUE lines.")
        })?;
        if !ENVIRONMENT_KEYS.contains(&key)
            || value.contains(['$', '`', '\0', '\r', '\n'])
            || value.len() > 4096
            || values.insert(key.to_owned(), value.to_owned()).is_some()
        {
            return Err(Error::invalid(
                "The operator environment contains an unsupported, repeated or unsafe setting.",
            ));
        }
    }
    Ok(values)
}

pub(super) fn setting<'a>(
    map: &'a BTreeMap<String, String>,
    key: &str,
    default: &'a str,
) -> &'a str {
    map.get(key).map_or(default, String::as_str)
}

pub(super) fn required_setting<'a>(
    map: &'a BTreeMap<String, String>,
    key: &str,
) -> Result<&'a str> {
    map.get(key)
        .filter(|value| !value.is_empty())
        .map(String::as_str)
        .ok_or_else(|| missing(key))
}

pub(super) fn required_path(map: &BTreeMap<String, String>, key: &str) -> Result<PathBuf> {
    let value = required_setting(map, key)?;
    let path = PathBuf::from(value);
    if !path.is_absolute()
        || value.contains([':', '\0', '\n', '\r'])
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(Error::invalid(
            "An operator path must be absolute and safe for container mounting.",
        ));
    }
    Ok(path)
}

/// An empty value is one that was not given.
pub(super) fn optional_path(map: &BTreeMap<String, String>, key: &str) -> Result<Option<PathBuf>> {
    match setting(map, key, "") {
        "" => Ok(None),
        _ => required_path(map, key).map(Some),
    }
}

pub(super) fn number(
    map: &BTreeMap<String, String>,
    key: &str,
    default: u64,
    minimum: u64,
    maximum: u64,
) -> Result<u64> {
    let parsed = setting(map, key, "")
        .parse::<u64>()
        .or_else(|_| {
            if !map.contains_key(key) {
                Ok(default)
            } else {
                Err(())
            }
        })
        .map_err(|_| Error::invalid("An operator numeric setting is invalid."))?;
    if !(minimum..=maximum).contains(&parsed) {
        return Err(Error::invalid(
            "An operator numeric setting exceeds its bounds.",
        ));
    }
    Ok(parsed)
}

/// A time of the day as `HH:MM`, or nothing. The timer of the host takes it, so only its form counts here.
pub(super) fn daily_time(map: &BTreeMap<String, String>, key: &str) -> Result<()> {
    let value = setting(map, key, "");
    let valid = matches!(value.as_bytes(), [a, b, b':', c, d]
        if [a, b, c, d].iter().all(|digit| digit.is_ascii_digit())
            && value[..2] < *"24" && value[3..] < *"60");
    if value.is_empty() || valid {
        Ok(())
    } else {
        Err(Error::invalid(
            "The time of the daily backup must be HH:MM, such as 03:20.",
        ))
    }
}

/// The key of the repository goes there, so it has to be one plain https address. Or a folder of
/// this computer, as `file:///srv/releases`.
pub(super) fn releases_from(values: &BTreeMap<String, String>) -> Result<ReleasesFrom> {
    let Some(address) = values.get("MUSELENS_RELEASES_ADDRESS") else {
        return Ok(ReleasesFrom::GitHub(product_releases()));
    };
    let url = Url::parse(address).ok().filter(|url| {
        matches!(url.scheme(), "https" | "file")
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.path().len() > 1
            && !url.path().ends_with('/')
            && url.as_str() == address
    });
    let from = url.and_then(|url| match url.scheme() {
        "file" => url.to_file_path().ok().map(ReleasesFrom::Folder),
        _ => Some(ReleasesFrom::GitHub(url.into())),
    });
    from.ok_or_else(|| Error::invalid("The address of the releases is invalid."))
}

pub(super) fn client_network(values: &BTreeMap<String, String>) -> Result<String> {
    let network = setting(values, "MUSELENS_POSTGRES_CLIENT_NETWORK", "bridge");
    if network.is_empty()
        || network.len() > 128
        || matches!(network, "host" | "none" | "container")
        || !network.as_bytes()[0].is_ascii_alphanumeric()
        || !network
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
    {
        return Err(Error::invalid(
            "The PostgreSQL client must use a safe named Docker network.",
        ));
    }
    Ok(network.to_owned())
}

pub(super) fn immutable_image_reference(raw: &str) -> Result<String> {
    let (repository_and_tag, digest) = raw.split_once("@sha256:").ok_or_else(|| {
        Error::invalid("An external container image must use a tag and immutable SHA-256 digest.")
    })?;
    let tagged_name = repository_and_tag.rsplit('/').next().unwrap_or_default();
    let valid_tag = tagged_name
        .split_once(':')
        .is_some_and(|(name, tag)| !name.is_empty() && !tag.is_empty());
    if raw.len() > 320
        || raw.starts_with('-')
        || raw.starts_with('/')
        || repository_and_tag.contains('@')
        || !valid_tag
        || !repository_and_tag.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-' | b':')
        })
        || !lower_hex_digest(digest)
    {
        return Err(Error::invalid(
            "An external container image must use a safe tag and immutable SHA-256 digest.",
        ));
    }
    Ok(raw.to_owned())
}

pub(super) fn lower_hex_digest(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// An address for documents, which no computer has: a server that has no proxy trusts nobody.
pub const NO_PROXY: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);

pub(super) fn trusted_edge_address(values: &BTreeMap<String, String>) -> Result<Ipv4Addr> {
    let address = required_setting(values, "MUSELENS_TRUSTED_EDGE_ADDRESS")?
        .parse::<Ipv4Addr>()
        .map_err(|_| {
            Error::invalid("The trusted edge address must be one private IPv4 address.")
        })?;
    if address == NO_PROXY {
        return Ok(address);
    }
    if !address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_unspecified()
        || address.is_broadcast()
        || address.is_multicast()
    {
        return Err(Error::invalid(
            "The trusted edge address must be a private LAN IPv4 unicast address.",
        ));
    }
    Ok(address)
}

pub(super) fn compose_duration_seconds(
    values: &BTreeMap<String, String>,
    key: &str,
    default: &str,
) -> Result<u64> {
    let raw = setting(values, key, default);
    let (number, multiplier) = raw
        .strip_suffix('s')
        .map(|value| (value, 1_u64))
        .or_else(|| raw.strip_suffix('m').map(|value| (value, 60_u64)))
        .ok_or_else(|| {
            Error::invalid("A service stop grace period must use whole seconds or minutes.")
        })?;
    if number.is_empty() || number.len() > 4 || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::invalid(
            "A service stop grace period must use whole seconds or minutes.",
        ));
    }
    let seconds = number
        .parse::<u64>()
        .ok()
        .and_then(|value| value.checked_mul(multiplier))
        .ok_or_else(|| Error::invalid("A service stop grace period is invalid."))?;
    if !(1..=3_600).contains(&seconds) {
        return Err(Error::invalid(
            "A service stop grace period exceeds its bounds.",
        ));
    }
    Ok(seconds)
}

pub(super) fn validate_stop_grace_periods(
    values: &BTreeMap<String, String>,
    api: &ApiProcessSettings,
    profiles: &ProfileProcessSettings,
    worker: &WorkerProcessSettings,
) -> Result<u64> {
    let service = compose_duration_seconds(values, "MUSELENS_SERVICE_STOP_GRACE_PERIOD", "2m")?;
    let api_grace = compose_duration_seconds(values, "MUSELENS_API_STOP_GRACE_PERIOD", "12m")?;
    let worker_grace =
        compose_duration_seconds(values, "MUSELENS_WORKER_STOP_GRACE_PERIOD", "10m")?;
    let gateway = compose_duration_seconds(values, "MUSELENS_GATEWAY_STOP_GRACE_PERIOD", "13m")?;
    if service <= u64::from(profiles.request_timeout_seconds)
        || api_grace <= u64::from(api.upload_timeout_seconds)
        || worker_grace <= u64::from(worker.lease_seconds)
        || gateway <= api_grace.max(service)
    {
        return Err(Error::invalid(
            "Service stop grace periods must exceed the work deadlines they protect.",
        ));
    }
    service
        .checked_add(api_grace)
        .and_then(|value| value.checked_add(worker_grace))
        .and_then(|value| value.checked_add(gateway))
        .and_then(|value| value.checked_add(60))
        .ok_or_else(|| Error::invalid("The combined service stop grace period is invalid."))
}
