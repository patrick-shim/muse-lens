//! Connecting this computer with the server.
use super::{connecting::ask_to_connect, *};

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct PendingEnrollment {
    pub(super) version: u8,
    pub(super) idempotency_key: Uuid,
    pub(super) agent_name: String,
    pub(super) os_name: String,
    pub(super) browser: String,
    pub(super) app_version: String,
    pub(super) protocol_version: u8,
    pub(super) architecture: String,
    pub(super) os_version: String,
    pub(super) processing_model_manifest: String,
    /// The server compares the whole request, so a later app must repeat it.
    /// Files of earlier apps do not have this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) capabilities: Option<serde_json::Map<String, Value>>,
}
impl PendingEnrollment {
    pub(super) fn request(
        &self,
        runtime: &Runtime,
        code: Option<&str>,
        name: Option<&str>,
    ) -> Result<Value> {
        if self.version != 2
            || self.os_name != Current::NAME
            || (self.browser != BROWSER
                && !Current::BROWSERS_BEFORE.contains(&self.browser.as_str()))
            || self.protocol_version != 1
            || self.processing_model_manifest != runtime.readiness.model_manifest
            || name.is_some_and(|name| name != self.agent_name)
        {
            return Err(Error::new(Kind::Bootstrap));
        }
        let code = code
            .filter(|code| {
                (32..=256).contains(&code.len())
                    && code.bytes().all(|byte| (33..=126).contains(&byte))
            })
            .ok_or_else(|| Error::new(Kind::Bootstrap))?;
        let mut capabilities = match &self.capabilities {
            Some(sent) => json!(sent),
            None => {
                let mut sent = runtime.capabilities();
                if let Some(sent) = sent.as_object_mut() {
                    for added in Current::CAPABILITIES_ADDED {
                        sent.remove(*added);
                    }
                    // The last engines knew one policy.
                    sent.insert("analysis_policy_contracts".to_owned(), json!([2]));
                }
                sent
            }
        };
        // A pending request keeps its original browser and digest. The current
        // runtime is advertised by the authenticated heartbeat before any claim.
        capabilities["browser"] = json!(self.browser);
        capabilities["architecture"] = json!(self.architecture);
        capabilities["os_version"] = json!(self.os_version);
        Ok(
            json!({"enrollment_code":code,"name":self.agent_name,"os_name":self.os_name,"app_version":self.app_version,"protocol_version":1,"capabilities":capabilities}),
        )
    }
}
pub async fn enroll(
    path: &Path,
    pipe: Arc<NativePipe>,
    code: Option<&str>,
    name: Option<&str>,
    cancel: &Cancellation,
) -> Result<BTreeMap<String, u64>> {
    let parent = path.parent().ok_or_else(|| Error::new(Kind::Bootstrap))?;
    bootstrap::private_directory(parent, true)?;
    // What is wrong with the address is known at once, and the rest takes a while.
    let server = match code {
        Some(address) if !address.contains('#') => {
            Some(crate::app::server_address::typed(address)?)
        }
        _ => None,
    };
    let reached = async {
        match &server {
            Some(server) => ApiClient::answers(server).await,
            None => Ok(()),
        }
    };
    let (runtime, ()) = tokio::try_join!(Runtime::detect(&pipe, name), reached)?;
    let _owner = StateLock::acquire(
        &parent.join("campaign-run.lock"),
        true,
        Duration::from_secs(1),
    )?;
    let code = match code {
        // The address alone: the owner accepts this computer on the server.
        _ if server.is_some() => {
            let server = server.as_deref();
            return ask_to_connect(path, parent, &runtime, &pipe, server, name, cancel).await;
        }
        None if parent.join("connection-request.json").exists() => {
            return ask_to_connect(path, parent, &runtime, &pipe, None, name, cancel).await;
        }
        code => code.map(ConnectionCode::parse).transpose()?,
    };
    connect(path, parent, &runtime, code, name).await
}
pub(super) async fn connect(
    path: &Path,
    parent: &Path,
    runtime: &Runtime,
    code: Option<ConnectionCode<'_>>,
    name: Option<&str>,
) -> Result<BTreeMap<String, u64>> {
    let pending = parent.join("enrollment-pending.json");
    let server = code.as_ref().map(|code| code.server.as_str());
    let enrollments = match (still_known(path, runtime, server).await, code) {
        (Ok(()), _) => 0,
        // The server took this computer out, or it was never connected as a whole. With a new
        // code it comes as a new one. Work of the old one is forgotten when it is next looked at.
        (Err(error), Some(code))
            if matches!(error.kind, Kind::Authentication | Kind::Bootstrap) =>
        {
            introduce(path, parent, &pending, runtime, code, name).await?;
            1
        }
        (Err(error), _) => return Err(error),
    };
    if pending.exists() {
        bootstrap::remove_private(&pending)?;
    }
    Ok(connected(enrollments))
}
/// Whether this computer was connected anew, or was known already.
pub(super) fn connected(anew: u64) -> BTreeMap<String, u64> {
    BTreeMap::from([
        ("enrollments".to_owned(), anew),
        ("checks".to_owned(), 1 - anew),
    ])
}
/// The server takes this computer for the one that it was. It may have another address now.
pub(super) async fn still_known(
    path: &Path,
    runtime: &Runtime,
    server: Option<&str>,
) -> Result<()> {
    if !path.exists() {
        return Err(Error::new(Kind::Bootstrap));
    }
    let known = bootstrap::load(path)?;
    let mut now = known.clone();
    if let Some(server) = server {
        server.clone_into(&mut now.control_plane.api_url);
    }
    ApiClient::enrolled(&now)?
        .ask(
            Method::POST,
            &format!("/api/v1/agents/{}/heartbeat", now.control_plane.agent_id),
            Some(&runtime.heartbeat()),
            Some(Uuid::new_v4()),
            AgentHeartbeatResponse::decode,
        )
        .await?;
    if now.control_plane.api_url != known.control_plane.api_url {
        keep(path, now)?;
    }
    Ok(())
}
pub(super) fn keep(path: &Path, mut connection: Bootstrap) -> Result<()> {
    // The key lies beside this file. Without a path both may move together.
    let folder = path.parent().ok_or_else(|| Error::new(Kind::Bootstrap))?;
    if let Ok(beside) = connection.control_plane.token_file.strip_prefix(folder) {
        connection.control_plane.token_file = beside.to_owned();
    }
    let contents = toml::to_string(&connection).map_err(crate::base::error::protocol)?;
    bootstrap::atomic_private(path, contents.as_bytes(), true)
}
/// The request of an earlier try. What cannot be read as one is none.
fn kept(path: &Path) -> Result<Option<PendingEnrollment>> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Error::new(Kind::Bootstrap)),
    }
    let bytes = bootstrap::read_regular(path, 16384, true)?;
    Ok(strict_json::parse(&bytes, 16384)
        .ok()
        .and_then(|kept| serde_json::from_value(kept).ok()))
}
/// As a computer that the server has not seen yet. A lost answer is asked for again with the
/// same request, and whatever an earlier try left behind gives way to the answer.
async fn introduce(
    path: &Path,
    parent: &Path,
    pending_path: &Path,
    runtime: &Runtime,
    code: ConnectionCode<'_>,
    name: Option<&str>,
) -> Result<()> {
    // The server may have taken the kept request already, so it is repeated as it is. One that
    // nobody can send any more, or that has another name, would stand in the way for ever.
    let kept = kept(pending_path)?.and_then(|kept| {
        let body = kept.request(runtime, Some(code.secret), name).ok()?;
        EnrollmentRequest::decode(body.clone()).ok()?;
        Some((kept, body))
    });
    let (pending, body) = match kept {
        Some(kept) => kept,
        None => {
            let pending = PendingEnrollment {
                version: 2,
                idempotency_key: Uuid::new_v4(),
                agent_name: runtime.name.clone(),
                os_name: Current::NAME.to_owned(),
                browser: BROWSER.to_owned(),
                app_version: muselens_core::CLIENT_VERSION.to_owned(),
                protocol_version: 1,
                architecture: std::env::consts::ARCH.to_owned(),
                os_version: runtime.os_version.clone(),
                processing_model_manifest: runtime.readiness.model_manifest.clone(),
                capabilities: runtime.capabilities().as_object().cloned(),
            };
            // Not kept before it can be sent.
            let body = pending.request(runtime, Some(code.secret), name)?;
            EnrollmentRequest::decode(body.clone())?;
            bootstrap::atomic_private(
                pending_path,
                muselens_core::base::canonical::to_string(&pending)?.as_bytes(),
                true,
            )?;
            (pending, body)
        }
    };
    let answer = ApiClient::enrollment(&code.server)
        .await?
        .ask(
            Method::POST,
            "/api/v1/agents/enroll",
            Some(&body),
            Some(pending.idempotency_key),
            EnrollmentResponse::decode,
        )
        .await;
    if answer.as_ref().is_err_and(Error::definite) {
        // The server will never take this one, and the next may say something else.
        bootstrap::remove_private(pending_path)?;
    }
    let enrolled = answer?;
    let token_file = parent.join("agent.token");
    keep(
        path,
        Bootstrap {
            bootstrap_version: 1,
            control_plane: ControlPlane {
                api_url: code.server,
                agent_id: enrolled.agent_id,
                token_file: token_file.clone(),
            },
        },
    )?;
    bootstrap::write_token(&token_file, &enrolled.agent_token)?;
    bootstrap::token(&bootstrap::load(path)?)?;
    Ok(())
}
