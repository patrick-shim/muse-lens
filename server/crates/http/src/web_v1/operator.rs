//! What only the command of the owner asks for: the records behind the screens, the rules of
//! collecting, and where photos are kept. No screen shows them. Open at home only.
use super::{
    ApiResult, WebV1State, changing, cleanup::asked, jobs, profiles::body_up_to, signed_in,
};
use crate::base::routers::Routes;
use axum::{
    Json,
    extract::{Path, RawQuery, Request, State},
    http::HeaderMap,
};
use muselens_core::{
    Error, Result,
    photos::photo_catalog::{PhotoCatalog, PhotoPage},
    services::control::{
        Administration, ArchiveRecord, ArchiveRegistration, Archives, AuditRecord,
        ConfigurationRevision, Configurations, Dashboard, JobAdministration,
        ProfileDeletionCandidate, ProfileRecord, ProfileSelection, ProfileSettings, Profiles,
        StorageDiagnostics, StorageLocation, validate_profile_selection,
    },
    setup::configuration::{ValidatedConfiguration, default_configuration},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use uuid::Uuid;

/// A document of rules, or 1,000 chosen profiles.
const BODY: usize = 256 * 1024;
const LONGEST_NOTE: usize = 2_000;
const AUDITS: i64 = 100;

#[derive(Clone)]
pub struct OperatorState {
    pub page: WebV1State,
    pub photos: Arc<dyn PhotoCatalog>,
    pub profiles: Arc<dyn Profiles>,
    pub configurations: Arc<dyn Configurations>,
    pub archives: Arc<dyn Archives>,
    pub administration: Arc<dyn Administration>,
    pub jobs: Arc<dyn JobAdministration>,
}

pub(crate) fn routes() -> Routes<OperatorState> {
    Routes::new()
        .get("/web/v1/overview", overview)
        .get("/web/v1/profiles/records", profile_records)
        .put("/web/v1/profiles/{id}/settings", profile_settings)
        .post("/web/v1/profiles/delete/plan", deletion_plan)
        .post("/web/v1/profiles/delete", delete_profiles)
        .get("/web/v1/jobs", jobs::list)
        .post("/web/v1/jobs/cancel", jobs::cancel_waiting)
        .post("/web/v1/jobs/{job_id}/cancel", jobs::cancel)
        .get("/web/v1/configuration", configuration)
        .post("/web/v1/configuration", create_configuration)
        .post(
            "/web/v1/configuration/{revision_id}/activate",
            activate_configuration,
        )
        .get("/web/v1/storage", storage)
        .post("/web/v1/storage", register_storage)
        .get("/web/v1/photos/records", photo_records)
        .get("/web/v1/audit", audit)
}

fn invalid() -> Error {
    Error::invalid("Request validation failed.")
}
/// As `asked`, for the few that send a whole document or a long list.
async fn asked_much<T: serde::de::DeserializeOwned>(
    s: &OperatorState,
    request: Request,
    id: impl Fn(&T) -> Uuid,
) -> ApiResult<(String, T)> {
    let (parts, content) = request.into_parts();
    let admin = changing(&s.page, &parts.headers).await?;
    let input = body_up_to(&parts.headers, content, BODY).await?;
    if id(&input).is_nil() {
        return Err(invalid().into());
    }
    Ok((admin.username, input))
}

async fn overview(
    State(s): State<OperatorState>,
    headers: HeaderMap,
) -> ApiResult<Json<Dashboard>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.administration.dashboard().await?))
}

#[derive(Serialize)]
struct Records {
    profiles: Vec<ProfileRecord>,
}
async fn profile_records(
    State(s): State<OperatorState>,
    headers: HeaderMap,
) -> ApiResult<Json<Records>> {
    signed_in(&s.page, &headers).await?;
    let profiles = s.profiles.list_profiles().await?;
    Ok(Json(Records { profiles }))
}
/// All that is kept of a profile. `row_version` is the one that the owner saw.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsChange {
    request_id: Uuid,
    username: String,
    folder: String,
    enabled: bool,
    display_order: i64,
    selection_weight: i64,
    overrides: Value,
    row_version: i64,
}
async fn profile_settings(
    State(s): State<OperatorState>,
    Path(id): Path<i64>,
    request: Request,
) -> ApiResult<Json<Records>> {
    let (who, input) = asked_much(&s, request, |input: &SettingsChange| input.request_id).await?;
    if id < 1
        || input.display_order < 1
        || input.row_version < 1
        || !(1..=1000).contains(&input.selection_weight)
        || !input.overrides.is_object()
    {
        return Err(invalid().into());
    }
    let settings = ProfileSettings {
        username: &input.username,
        folder: &input.folder,
        enabled: input.enabled,
        display_order: input.display_order,
        selection_weight: input.selection_weight,
        overrides: &input.overrides,
        row_version: input.row_version,
    };
    s.profiles
        .update_profile_settings(id, settings, &who)
        .await?;
    let mut profiles = s.profiles.list_profiles().await?;
    profiles.retain(|profile| profile.id == id);
    Ok(Json(Records { profiles }))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChosenProfiles {
    request_id: Uuid,
    profiles: Vec<ProfileSelection>,
}
#[derive(Serialize)]
struct Deletion {
    profiles: Vec<ProfileDeletionCandidate>,
    /// Nobody works on any of them.
    can_delete: bool,
}
async fn deletion_plan(
    State(s): State<OperatorState>,
    request: Request,
) -> ApiResult<Json<Deletion>> {
    let (_, input) = asked_much(&s, request, |input: &ChosenProfiles| input.request_id).await?;
    validate_profile_selection(&input.profiles)?;
    let plan = s.profiles.plan_profile_deletion(&input.profiles).await?;
    Ok(Json(Deletion {
        can_delete: plan.can_delete(),
        profiles: plan.profiles,
    }))
}
#[derive(Serialize)]
struct Deleted {
    deleted: u64,
}
async fn delete_profiles(
    State(s): State<OperatorState>,
    request: Request,
) -> ApiResult<Json<Deleted>> {
    let (who, input) = asked_much(&s, request, |input: &ChosenProfiles| input.request_id).await?;
    validate_profile_selection(&input.profiles)?;
    let deleted = s.profiles.delete_profiles(&input.profiles, &who).await?;
    Ok(Json(Deleted { deleted }))
}

#[derive(Serialize)]
struct Configuration {
    /// The rules in use, or those that the server begins with.
    document: Value,
    revisions: Vec<ConfigurationRevision>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewConfiguration {
    request_id: Uuid,
    document: Value,
    #[serde(default)]
    note: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Activation {
    request_id: Uuid,
}
impl OperatorState {
    async fn rules(&self) -> Result<Configuration> {
        let revisions = self.configurations.list_config_revisions().await?;
        let used = revisions.iter().find(|revision| revision.active);
        let document = match used {
            Some(revision) => revision.document.clone(),
            None => default_configuration()?.into_value(),
        };
        Ok(Configuration {
            document,
            revisions,
        })
    }
    async fn places(&self) -> Result<Storage> {
        let (archives, locations, diagnostics) = tokio::try_join!(
            self.archives.list_server_archives(),
            self.archives.storage_locations(),
            self.archives.diagnostics()
        )?;
        Ok(Storage {
            archives,
            locations,
            diagnostics,
        })
    }
}
async fn configuration(
    State(s): State<OperatorState>,
    headers: HeaderMap,
) -> ApiResult<Json<Configuration>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.rules().await?))
}
async fn create_configuration(
    State(s): State<OperatorState>,
    request: Request,
) -> ApiResult<Json<ConfigurationRevision>> {
    let (who, input) = asked_much(&s, request, |input: &NewConfiguration| input.request_id).await?;
    if input.note.len() > LONGEST_NOTE {
        return Err(invalid().into());
    }
    let document = ValidatedConfiguration::new(input.document)?;
    Ok(Json(
        s.configurations
            .create_config_revision(&document, &who, Some(&input.note))
            .await?,
    ))
}
async fn activate_configuration(
    State(s): State<OperatorState>,
    Path(id): Path<i64>,
    request: Request,
) -> ApiResult<Json<Configuration>> {
    let (who, _) = asked(&s.page, request, |input: &Activation| input.request_id).await?;
    if id < 1 {
        return Err(invalid().into());
    }
    s.configurations.activate_config(id, &who).await?;
    Ok(Json(s.rules().await?))
}

#[derive(Serialize)]
struct Storage {
    archives: Vec<ArchiveRecord>,
    locations: Vec<StorageLocation>,
    diagnostics: StorageDiagnostics,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    request_id: Uuid,
    location_key: String,
    archive_uuid: Uuid,
    enabled: bool,
    #[serde(default)]
    scanner_source_id: Option<Uuid>,
    #[serde(default)]
    scanner_relative_prefix: Option<String>,
    #[serde(default)]
    clear_scanner_binding: bool,
}
async fn storage(State(s): State<OperatorState>, headers: HeaderMap) -> ApiResult<Json<Storage>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.places().await?))
}
async fn register_storage(
    State(s): State<OperatorState>,
    request: Request,
) -> ApiResult<Json<Storage>> {
    let (who, input) = asked(&s.page, request, |input: &Registration| input.request_id).await?;
    if !(1..=128).contains(&input.location_key.len()) {
        return Err(invalid().into());
    }
    let archive = ArchiveRegistration {
        location_key: &input.location_key,
        archive_uuid: input.archive_uuid,
        enabled: input.enabled,
        scanner_source_id: input.scanner_source_id,
        scanner_relative_prefix: input
            .scanner_relative_prefix
            .as_deref()
            .map(str::trim)
            .filter(|prefix| !prefix.is_empty()),
        clear_scanner_binding: input.clear_scanner_binding,
    };
    s.archives.register_server_archive(archive, &who).await?;
    Ok(Json(s.places().await?))
}

/// The page before the photo with this number.
fn before(query: Option<&str>) -> Result<Option<i64>> {
    let Some(query) = query else { return Ok(None) };
    let wrong = || Error::invalid("The question is not known.");
    let value = query.strip_prefix("before=").ok_or_else(wrong)?;
    let number: i64 = value.parse().map_err(|_| wrong())?;
    if number <= 0 || value != number.to_string() {
        return Err(wrong());
    }
    Ok(Some(number))
}
async fn photo_records(
    State(s): State<OperatorState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> ApiResult<Json<PhotoPage>> {
    signed_in(&s.page, &headers).await?;
    Ok(Json(s.photos.photo_page(before(query.as_deref())?).await?))
}
#[derive(Serialize)]
struct Audit {
    events: Vec<AuditRecord>,
}
async fn audit(State(s): State<OperatorState>, headers: HeaderMap) -> ApiResult<Json<Audit>> {
    signed_in(&s.page, &headers).await?;
    let events = s.administration.recent_audit(AUDITS).await?;
    Ok(Json(Audit { events }))
}
