//! The first page, collection settings, the computers with the app, storage and the log.
use super::*;

pub(super) async fn dashboard(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    render(
        &s,
        "dashboard.html",
        json!({"title":"Overview","stats":s.administration.dashboard().await?,"refresh":true}),
        Some(&a),
        StatusCode::OK,
    )
}
pub(super) async fn configuration(
    State(s): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    let revisions = s.configurations.list_config_revisions().await?;
    let document = revisions
        .iter()
        .find(|r| r.active)
        .map(|r| r.document.clone())
        .unwrap_or(default_configuration()?.into_value());
    render(
        &s,
        "configuration.html",
        json!({"title":"Configuration","revisions":revisions,"document":serde_json::to_string_pretty(&document).map_err(|_|invalid())?}),
        Some(&a),
        StatusCode::OK,
    )
}
pub(super) async fn configuration_create(
    State(s): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(
        request,
        s.max_json_bytes,
        &["csrf_token", "document", "note"],
    )
    .await?;
    csrf(&s, &a, &h, &f)?;
    let document = ValidatedConfiguration::new(f.json("document", None)?)?;
    s.configurations
        .create_config_revision(&document, &a.username, Some(f.optional("note", 2000)?))
        .await?;
    Ok(Redirect::to("/configuration").into_response())
}
pub(super) async fn configuration_activate(
    State(s): State<WebState>,
    Path(id): Path<i64>,
    request: Request,
) -> HttpResult<Response> {
    if id < 1 {
        return Err(invalid());
    }
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(request, s.max_json_bytes, &["csrf_token"]).await?;
    csrf(&s, &a, &h, &f)?;
    s.configurations.activate_config(id, &a.username).await?;
    Ok(Redirect::to("/configuration").into_response())
}
pub(super) async fn clients(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    render(
        &s,
        "clients.html",
        json!({"title":"Clients","agents":s.agents.list_agents().await?}),
        Some(&a),
        StatusCode::OK,
    )
}
/// The code tells the app its one-time secret and where the server is at home.
pub(super) async fn enrollment(
    State(s): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(
        request,
        s.max_json_bytes,
        &["csrf_token", "label", "lifetime_minutes"],
    )
    .await?;
    csrf(&s, &a, &h, &f)?;
    let code = s
        .agents
        .create_enrollment_code(
            &a.username,
            Some(f.optional("label", 256)?),
            f.number("lifetime_minutes", 1, 1440, Some(15))?,
        )
        .await?;
    render(
        &s,
        "enrollment.html",
        json!({"title":"Enrollment code","code":format!("{}#{code}", s.addresses.home)}),
        Some(&a),
        StatusCode::OK,
    )
}
pub(super) async fn agent_revoke(
    State(s): State<WebState>,
    Path(id): Path<Uuid>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(request, s.max_json_bytes, &["csrf_token"]).await?;
    csrf(&s, &a, &h, &f)?;
    s.agents
        .revoke_agent(id, Default::default(), &a.username)
        .await?;
    Ok(Redirect::to("/clients").into_response())
}
pub(super) async fn storage(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    let (archives, locations, diagnostics) = tokio::try_join!(
        s.archives.list_server_archives(),
        s.archives.storage_locations(),
        s.archives.diagnostics()
    )?;
    render(
        &s,
        "storage.html",
        json!({"title":"Storage","archives":archives,"locations":locations,"diagnostics":diagnostics}),
        Some(&a),
        StatusCode::OK,
    )
}
pub(super) async fn storage_register(
    State(s): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(
        request,
        s.max_json_bytes,
        &[
            "csrf_token",
            "location_key",
            "archive_uuid",
            "scanner_source_id",
            "scanner_relative_prefix",
            "clear_scanner_binding",
            "enabled",
        ],
    )
    .await?;
    csrf(&s, &a, &h, &f)?;
    let scanner = f.optional("scanner_source_id", 36)?.trim();
    let prefix = f.optional("scanner_relative_prefix", 1024)?.trim();
    let source = if scanner.is_empty() {
        None
    } else {
        Some(scanner.parse().map_err(|_| invalid())?)
    };
    s.archives
        .register_server_archive(
            ArchiveRegistration {
                location_key: f.required("location_key", 128)?,
                archive_uuid: f
                    .required("archive_uuid", 36)?
                    .parse()
                    .map_err(|_| invalid())?,
                enabled: f.boolean("enabled")?,
                scanner_source_id: source,
                scanner_relative_prefix: if prefix.is_empty() {
                    None
                } else {
                    Some(prefix)
                },
                clear_scanner_binding: f.boolean("clear_scanner_binding")?,
            },
            &a.username,
        )
        .await?;
    Ok(Redirect::to("/storage").into_response())
}
pub(super) async fn audit(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    render(
        &s,
        "audit.html",
        json!({"title":"Audit","events":s.administration.recent_audit(100).await?}),
        Some(&a),
        StatusCode::OK,
    )
}
