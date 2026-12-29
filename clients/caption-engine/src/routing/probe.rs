use super::{Target, cache};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::OnceLock;
use std::time::Duration;
use url::{Host, Url};

pub(super) fn validate(target: &Target) -> Option<(Url, bool)> {
    if target.id > 2
        || target.model.is_empty()
        || target.model.len() > 200
        || target.model.trim() != target.model
        || target.model.chars().any(char::is_control)
        || digest(&target.digest).is_none()
    {
        return None;
    }
    let url = Url::parse(&target.origin).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return None;
    }
    let ip = match url.host()? {
        Host::Ipv4(ip) if ip.is_loopback() || ip.is_private() => IpAddr::V4(ip),
        Host::Ipv6(ip) if ip.is_loopback() || ip.is_unique_local() => IpAddr::V6(ip),
        // localhost is a fixed loopback alias, never resolved through external DNS.
        Host::Domain("localhost") => IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        _ => return None,
    };
    let local = ip.is_loopback() || UdpSocket::bind(SocketAddr::new(ip, 0)).is_ok();
    Some((url, local))
}
fn digest(value: &str) -> Option<&str> {
    let value = value.strip_prefix("sha256:").unwrap_or(value);
    (value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())).then_some(value)
}
type ProbeResult<T> = std::result::Result<T, &'static str>;
fn network(error: reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "timed_out"
    } else {
        "offline"
    }
}
async fn body(mut response: reqwest::Response) -> ProbeResult<Value> {
    const MAXIMUM: usize = 4 * 1024 * 1024;
    if !response.status().is_success() {
        return Err("service_error");
    }
    if response
        .content_length()
        .is_some_and(|n| n > MAXIMUM as u64)
    {
        return Err("invalid_response");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if bytes.len() + chunk.len() > MAXIMUM {
            return Err("invalid_response");
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "invalid_response")
}
async fn post(
    client: &reqwest::Client,
    origin: &Url,
    path: &str,
    value: Value,
    seconds: u64,
) -> ProbeResult<Value> {
    body(
        client
            .post(origin.join(path).map_err(|_| "invalid_target")?)
            .timeout(Duration::from_secs(seconds))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(&value).map_err(|_| "invalid_target")?)
            .send()
            .await
            .map_err(network)?,
    )
    .await
}
#[derive(Debug, PartialEq, Eq)]
enum Residency {
    Unloaded,
    Gpu,
    Cpu,
}
fn residency(ps: &Value, target: &Target) -> Option<Residency> {
    let models = ps.get("models")?.as_array()?;
    Some(match models.iter().find(|m| exact(m, target)) {
        None => Residency::Unloaded,
        Some(model)
            if model
                .get("size_vram")
                .and_then(Value::as_u64)
                .is_some_and(|n| n > 0) =>
        {
            Residency::Gpu
        }
        Some(_) => Residency::Cpu,
    })
}
async fn gpu(client: &reqwest::Client, origin: &Url, target: &Target) -> ProbeResult<Residency> {
    let ps = body(
        client
            .get(origin.join("api/ps").map_err(|_| "invalid_target")?)
            .send()
            .await
            .map_err(network)?,
    )
    .await?;
    residency(&ps, target).ok_or("invalid_response")
}

fn named(value: &Value, target: &Target) -> bool {
    let name = value
        .get("name")
        .or_else(|| value.get("model"))
        .and_then(Value::as_str);
    name == Some(target.model.as_str())
        || (!target.model.contains(':')
            && name == Some(format!("{}:latest", target.model).as_str()))
}
fn exact(value: &Value, target: &Target) -> bool {
    named(value, target)
        && value.get("digest").and_then(Value::as_str).and_then(digest) == digest(&target.digest)
}
fn cloud(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(key, value)| {
            ((key == "remote_host" || key == "remote_model")
                && value.as_str().is_some_and(|s| !s.is_empty()))
                || (key == "cloud" && value.as_bool() == Some(true))
                || cloud(value)
        }),
        Value::Array(values) => values.iter().any(cloud),
        _ => false,
    }
}
pub(super) struct Measurement {
    pub ms: u64,
    pub confirm: u64,
    pub load: u64,
}
fn content(value: &Value) -> ProbeResult<()> {
    if cloud(value) {
        return Err("cloud_model");
    }
    if value.get("done").and_then(Value::as_bool) != Some(true)
        || value
            .pointer("/message/content")
            .and_then(Value::as_str)
            .is_none_or(|text| text.trim().is_empty())
    {
        return Err("invalid_response");
    }
    Ok(())
}
fn elapsed(value: &Value, wall: Duration) -> ProbeResult<u64> {
    content(value)?;
    let load = value
        .get("load_duration")
        .and_then(Value::as_u64)
        .ok_or("invalid_response")?;
    let ms = wall
        .checked_sub(Duration::from_nanos(load))
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
        .ok_or("invalid_response")?;
    if !(1..=300_000).contains(&ms) {
        return Err("invalid_response");
    }
    Ok(ms)
}
/// One client for all checks of this program. Making one reads every certificate of the system,
/// which can take seconds on a busy Mac, and a plain address needs none of them.
/// No connection is kept: the next check may come after a sleep.
pub(super) fn client(origin: &Url) -> ProbeResult<reqwest::Client> {
    static PLAIN: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    static SECURE: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    let secure = origin.scheme() == "https";
    if secure { &SECURE } else { &PLAIN }
        .get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .tls_built_in_root_certs(secure)
                .pool_max_idle_per_host(0)
                .connect_timeout(Duration::from_secs(2))
                .timeout(Duration::from_secs(3))
                .build()
                .ok()
        })
        .clone()
        .ok_or("offline")
}
/// What an address answered before any model is run on it.
pub(super) struct Listing {
    client: reqwest::Client,
    origin: Url,
    installed: Value,
    /// Equal for two addresses of one computer. Each computer records its own
    /// time of pulling a model, so two computers with equal models still differ.
    pub fingerprint: Option<String>,
}
fn fingerprint(models: &[Value]) -> Option<String> {
    let mut rows = models
        .iter()
        .map(|m| {
            let field = |name| m.get(name).and_then(Value::as_str);
            Some(format!(
                "{}\0{}\0{}",
                field("name")?,
                field("digest")?,
                field("modified_at")?
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    rows.sort_unstable();
    (!rows.is_empty()).then(|| rows.join("\n"))
}
pub(super) async fn list(target: &Target) -> ProbeResult<Listing> {
    let (origin, _) = validate(target).ok_or("invalid_target")?;
    if target.model.to_ascii_lowercase().contains("cloud") {
        return Err("cloud_model");
    }
    let client = client(&origin)?;
    let tags = body(
        client
            .get(origin.join("api/tags").map_err(|_| "invalid_target")?)
            .send()
            .await
            .map_err(network)?,
    )
    .await?;
    let models = tags
        .get("models")
        .and_then(Value::as_array)
        .ok_or("invalid_response")?;
    let installed = models
        .iter()
        .find(|m| exact(m, target))
        // Another one by this name was pulled since, or it was removed.
        .ok_or_else(|| match models.iter().any(|m| named(m, target)) {
            true => "changed_model",
            false => "missing_model",
        })?
        .clone();
    Ok(Listing {
        fingerprint: fingerprint(models),
        client,
        origin,
        installed,
    })
}
pub(super) async fn inspect(
    target: &Target,
    listing: &Listing,
    previous: Option<&cache::Entry>,
    timestamp: u64,
) -> ProbeResult<Option<Measurement>> {
    let Listing {
        client,
        origin,
        installed,
        ..
    } = listing;
    if cloud(installed) {
        return Err("cloud_model");
    }
    // A loaded CPU-only model cannot qualify even if old GPU evidence exists.
    let accelerated = gpu(client, origin, target).await?;
    if accelerated == Residency::Cpu {
        return Err("no_gpu");
    }
    let show = post(client, origin, "api/show", json!({"model":target.model}), 3).await?;
    if cloud(&show) {
        return Err("cloud_model");
    }
    if !show
        .get("capabilities")
        .and_then(Value::as_array)
        .is_some_and(|values| values.iter().any(|v| v.as_str() == Some("vision")))
    {
        return Err("no_vision");
    }
    let recent = previous
        .is_some_and(|entry| entry.speed(timestamp).is_some() && !entry.recovery_due(timestamp));
    if recent && accelerated == Residency::Gpu {
        return Ok(None);
    }
    let sample = include_bytes!("../../fixtures/object-fruits.jpg");
    let request = json!({"model":target.model,"think":false,"stream":false,"messages":[{"role":"user","content":"Describe the fruit in one short sentence.","images":[STANDARD.encode(sample)]}],"options":{"temperature":0,"seed":1,"num_predict":40},"keep_alive":"5m"});
    let first = post(client, origin, "api/chat", request.clone(), 25).await?;
    content(&first)?;
    if gpu(client, origin, target).await? != Residency::Gpu {
        return Err("no_gpu");
    }
    // An unloaded model must prove current acceleration, but keeps recent timings.
    if recent {
        return Ok(None);
    }
    let started = std::time::Instant::now();
    let warm = post(client, origin, "api/chat", request.clone(), 15).await?;
    let warm_wall = started.elapsed();
    let started = std::time::Instant::now();
    let confirm = post(client, origin, "api/chat", request, 15).await?;
    let confirm_wall = started.elapsed();
    Ok(Some(Measurement {
        ms: elapsed(&warm, warm_wall)?,
        confirm: elapsed(&confirm, confirm_wall)?,
        load: first
            .get("load_duration")
            .and_then(Value::as_u64)
            .ok_or("invalid_response")?
            / 1_000_000,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_gpu_identity_and_cold_cache_distinguish_cpu() {
        let target = Target {
            id: 0,
            origin: "http://127.0.0.1".into(),
            model: "vision:latest".into(),
            digest: "a".repeat(64),
        };
        assert_eq!(
            residency(&json!({"models":[]}), &target),
            Some(Residency::Unloaded)
        );
        assert_eq!(
            residency(
                &json!({"models":[{"name":"vision:latest","digest":target.digest,"size_vram":0}]}),
                &target
            ),
            Some(Residency::Cpu)
        );
        assert_eq!(
            residency(
                &json!({"models":[{"name":"vision:latest","digest":format!("sha256:{}",target.digest),"size_vram":1024}]}),
                &target
            ),
            Some(Residency::Gpu)
        );
        assert_eq!(
            residency(
                &json!({"models":[{"name":"vision:latest","digest":"b".repeat(64),"size_vram":1024}]}),
                &target
            ),
            Some(Residency::Unloaded)
        );
        assert!(cloud(
            &json!({"details":{"remote_host":"cloud.ollama.com"}})
        ));
    }
    #[test]
    fn benchmark_requires_real_completed_content_and_excludes_loading() {
        assert_eq!(
            content(&json!({"done":true,"message":{"content":""}})),
            Err("invalid_response")
        );
        assert_eq!(
            content(&json!({"done":false,"message":{"content":"fruit"}})),
            Err("invalid_response")
        );
        assert_eq!(
            content(
                &json!({"done":true,"remote_host":"cloud.example","message":{"content":"fruit"}})
            ),
            Err("cloud_model")
        );
        assert_eq!(
            elapsed(
                &json!({"done":true,"message":{"content":"fruit"},"total_duration":99_000_000_000u64,"load_duration":4_000_000_000u64}),
                Duration::from_secs(5)
            ),
            Ok(1000)
        );
    }
}
