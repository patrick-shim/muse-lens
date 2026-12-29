//! Atomic append-only accepted history and authoritative catalog identity binding.
mod statements;
use muselens_core::{
    Error, Result,
    base::{canonical, refusals::Refusal},
    photos::media::{ByteIdentity, CLIENT_EXECUTION, MediaWorkScope},
};
use serde_json::{Value, json};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

pub(crate) struct HistoryContext {
    pub(crate) asset_id: i64,
    pub(crate) task_id: Uuid,
    pub(crate) username: String,
    pub(crate) folder: String,
    pub(crate) storage_location_key: String,
    pub(crate) shortcode: String,
    pub(crate) stable_key: String,
    pub(crate) source_host: Option<String>,
    pub(crate) source_path: Option<String>,
    pub(crate) source_url_sha256: Option<String>,
    pub(crate) response_content_type: String,
    pub(crate) uncertain_policy: String,
}
impl HistoryContext {
    pub(crate) fn from_scope(scope: &MediaWorkScope) -> Self {
        Self {
            asset_id: scope.asset_id,
            task_id: scope.task_id,
            username: scope.username.clone(),
            folder: scope.folder.clone(),
            storage_location_key: scope.storage_location_key.clone(),
            shortcode: scope.shortcode.clone(),
            stable_key: scope.stable_key.clone(),
            source_host: scope.source_host.clone(),
            source_path: scope.source_path.clone(),
            source_url_sha256: scope.source_url_sha256.clone(),
            response_content_type: scope.response_content_type.clone(),
            uncertain_policy: scope
                .analysis_policy
                .historical_uncertain_policy()
                .to_owned(),
        }
    }
}
#[derive(Clone, Copy)]
pub(crate) struct CatalogBinding {
    pub(crate) media_object_id: i64,
    pub(crate) source_record_id: i64,
    pub(crate) media_source_link_id: i64,
    pub(crate) file_instance_id: i64,
    pub(crate) analysis_event_id: i64,
    pub(crate) provenance_event_id: i64,
}
pub(crate) struct HistoryPublication<'a> {
    pub(crate) retained: bool,
    pub(crate) action: &'a str,
    pub(crate) filename: Option<&'a str>,
    pub(crate) mtime_ns: Option<i64>,
    pub(crate) observed_at: &'a str,
}
struct Attribution {
    tool: String,
    version: String,
    model: String,
    policy: String,
    fingerprint: String,
    report_digest: String,
}
fn required<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .ok_or_else(|| Error::broken("Accepted history is missing required typed evidence."))
}
fn attribution(detection: &Value) -> Result<Attribution> {
    if detection["analysis_origin"] != CLIENT_EXECUTION {
        return Err(Error::broken(
            "Asset history requires genuine current client analysis.",
        ));
    }
    Ok(Attribution {
        tool: format!(
            "instagram-client/{}",
            required(detection, "runtime_provider")?
        ),
        version: required(detection, "analyzer_version")?.into(),
        model: required(detection, "model_manifest_sha256")?.into(),
        policy: required(detection, "decision_policy_version")?.into(),
        fingerprint: required(detection, "policy_sha256")?.into(),
        report_digest: required(detection, "report_sha256")?.into(),
    })
}
fn metadata_document(metadata: &Value) -> Result<Value> {
    let identity = ByteIdentity {
        byte_size: metadata["byte_size"]
            .as_u64()
            .ok_or_else(|| Error::broken("History byte size is invalid."))?,
        sha256: required(metadata, "sha256")?.into(),
        sha512: required(metadata, "sha512")?.into(),
        blake3: required(metadata, "blake3")?.into(),
    };
    identity.validate()?;
    let mut document = metadata.clone();
    let object = document
        .as_object_mut()
        .ok_or_else(|| Error::broken("History metadata must be an object."))?;
    for key in ["has_alpha", "is_animated", "exif_present"] {
        if let Some(value) = object.get(key).and_then(Value::as_bool) {
            object.insert(key.into(), json!(i32::from(value)));
        }
    }
    object.insert("hash_completeness".into(), json!("complete_triple_hash"));
    Ok(document)
}
fn checked_publication(publication: &HistoryPublication<'_>) -> Result<()> {
    if publication.retained && (publication.filename.is_none() || publication.mtime_ns.is_none())
        || !publication.retained
            && (publication.filename.is_some() || publication.mtime_ns.is_some())
    {
        return Err(Error::broken(
            "History publication must distinguish retained files from filtered observations.",
        ));
    }
    if let Some(name) = publication.filename {
        muselens_core::names::profiles::validate_folder_component(name)?;
    }
    if chrono::DateTime::parse_from_rfc3339(publication.observed_at).is_err() {
        return Err(Error::invalid("History observation time is invalid."));
    }
    Ok(())
}
pub(crate) async fn resolve_catalog(
    connection: &mut PgConnection,
    context: &HistoryContext,
    metadata: &Value,
    detection: &Value,
    publication: &HistoryPublication<'_>,
) -> Result<CatalogBinding> {
    checked_publication(publication)?;
    let attribution = attribution(detection)?;
    let mut data = metadata_document(metadata)?;
    let now = publication.observed_at;
    data["created_at"] = json!(now);
    data["first_observed_at"] = json!(now);
    let inserted: Option<i64> = sqlx::query_scalar(include_str!(
        "../../sql/compact/asset_history/insert_media_object.sql"
    ))
    .bind(&data)
    .fetch_optional(&mut *connection)
    .await
    .map_err(crate::database_error)?;
    let object = if let Some(id) = inserted {
        id
    } else {
        let existing = sqlx::query(statements::FIND_OBJECT)
            .bind(data["byte_size"].as_i64())
            .bind(required(&data, "sha256")?)
            .bind(required(&data, "blake3")?)
            .fetch_optional(&mut *connection)
            .await
            .map_err(crate::database_error)?
            .ok_or_else(|| Error::broken("Exact catalog media identity disappeared."))?;
        let id: i64 = existing.get("id");
        let sha512: Option<String> = existing.get("sha512");
        if sha512
            .as_deref()
            .is_some_and(|old| old != data["sha512"].as_str().unwrap_or_default())
        {
            return Err(Error::broken(
                "Catalog SHA-512 conflicts with exact media identity.",
            ));
        }
        if publication.retained && sha512.is_none() {
            sqlx::query(statements::COMPLETE_HASH)
                .bind(required(&data, "sha512")?)
                .bind(id)
                .execute(&mut *connection)
                .await
                .map_err(crate::database_error)?;
        }
        id
    };
    let source_metadata = canonical::to_string(
        &json!({"source_host":context.source_host,"source_path":context.source_path,"source_url_sha256":context.source_url_sha256,"response_content_type":context.response_content_type,"response_content_length":data["byte_size"]}),
    )?;
    let source = sqlx::query_scalar::<_, i64>(statements::SOURCE)
        .bind(&context.username)
        .bind(&context.shortcode)
        .bind(&context.stable_key)
        .bind(now)
        .bind(source_metadata)
        .fetch_optional(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    let source = if let Some(id) = source {
        id
    } else {
        sqlx::query_scalar(statements::FIND_SOURCE)
            .bind(&context.username)
            .bind(&context.shortcode)
            .bind(&context.stable_key)
            .fetch_one(&mut *connection)
            .await
            .map_err(crate::database_error)?
    };
    let link = sqlx::query_scalar::<_, i64>(statements::LINK)
        .bind(object)
        .bind(source)
        .bind(now)
        .fetch_optional(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    let link = if let Some(id) = link {
        id
    } else {
        sqlx::query_scalar(statements::FIND_LINK)
            .bind(object)
            .bind(source)
            .fetch_one(&mut *connection)
            .await
            .map_err(crate::database_error)?
    };
    // A name that belongs to another record, too: linked, and settled by the scanner.
    let (existing, state) = if let (true, Some(name)) = (publication.retained, publication.filename)
    {
        statements::place_at(connection, context, name, object).await?
    } else {
        (None, "filtered")
    };
    let file = if let Some(existing) = existing {
        if existing.get::<i64, _>("media_object_id") != object {
            return Err(Error::broken(
                "Archive path is cataloged for different bytes.",
            ));
        }
        let id: i64 = existing.get("id");
        sqlx::query(statements::REFRESH)
            .bind(data["byte_size"].as_i64())
            .bind(publication.mtime_ns)
            .bind(now)
            .bind(id)
            .execute(&mut *connection)
            .await
            .map_err(crate::database_error)?;
        id
    } else {
        sqlx::query_scalar(statements::ADD_PATH)
            .bind(object)
            .bind(&context.storage_location_key)
            .bind(&context.folder)
            .bind(publication.filename)
            .bind(state)
            .bind(data["byte_size"].as_i64())
            .bind(publication.mtime_ns)
            .bind(now)
            .bind(if publication.retained {
                Some(now)
            } else {
                None
            })
            .bind(if publication.retained {
                None
            } else {
                Some(now)
            })
            .fetch_one(&mut *connection)
            .await
            .map_err(crate::database_error)?
    };
    let evidence = canonical::to_string(detection)?;
    let evidence_digest = canonical::sha256(detection)?;
    let analysis = sqlx::query_scalar(statements::ANALYSIS)
        .bind(object)
        .bind(source)
        .bind(link)
        .bind(required(detection, "decision")?)
        .bind(publication.action)
        .bind(&attribution.tool)
        .bind(&attribution.version)
        .bind(&attribution.model)
        .bind(&attribution.policy)
        .bind(&attribution.fingerprint)
        .bind(evidence)
        .bind(evidence_digest)
        .bind(if detection["had_error"] == true {
            Some("DetectorError")
        } else {
            None
        })
        .bind(detection["decode_error"].as_str())
        .bind(detection["duration_ms"].as_f64())
        .bind(detection["started_at"].as_str().unwrap_or(now))
        .bind(now)
        .fetch_one(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    let provenance = sqlx::query_scalar(statements::PROVENANCE)
        .bind(object)
        .bind(source)
        .bind(link)
        .bind(file)
        .bind(&attribution.version)
        .bind(&attribution.report_digest)
        .bind(if publication.retained {
            "saved"
        } else {
            "filtered"
        })
        .bind(now)
        .fetch_one(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    Ok(CatalogBinding {
        media_object_id: object,
        source_record_id: source,
        media_source_link_id: link,
        file_instance_id: file,
        analysis_event_id: analysis,
        provenance_event_id: provenance,
    })
}

pub(crate) async fn commit_asset_history(
    connection: &mut PgConnection,
    context: &HistoryContext,
    metadata: &Value,
    detection: &Value,
    publication: &HistoryPublication<'_>,
    catalog: Option<&CatalogBinding>,
) -> Result<i64> {
    checked_publication(publication)?;
    let attribution = attribution(detection)?;
    let mut data = metadata_document(metadata)?;
    let now = publication.observed_at;
    let owned_catalog;
    if let Some(value) = catalog {
        owned_catalog = *value;
    } else {
        owned_catalog =
            resolve_catalog(connection, context, metadata, detection, publication).await?;
    }
    let catalog = owned_catalog;
    let asset: Option<i64> = sqlx::query_scalar(statements::LOCK)
        .bind(context.asset_id)
        .fetch_optional(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    if asset.is_none() {
        return Err(Error::refused(
            Refusal::PhotoUnknown,
            "Accepted asset history no longer has its source asset.",
        ));
    }
    let attempt: i64 = sqlx::query_scalar(statements::ATTEMPT_COUNT)
        .bind(context.asset_id)
        .fetch_one(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    let attempt_id: i64 = sqlx::query_scalar(statements::ATTEMPT)
        .bind(context.asset_id)
        .bind(attempt)
        .bind(if publication.retained {
            "saved"
        } else {
            "filtered"
        })
        .bind(&context.source_host)
        .bind(&context.source_path)
        .bind(&context.source_url_sha256)
        .bind(&context.response_content_type)
        .bind(data["byte_size"].as_i64())
        .bind(publication.filename)
        .bind(required(&data, "sha256")?)
        .bind(required(&data, "sha512")?)
        .bind(required(&data, "blake3")?)
        .bind(now)
        .fetch_one(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    for (key, value) in [
        ("asset_id", json!(context.asset_id)),
        ("attempt_id", json!(attempt_id)),
        (
            "origin",
            json!(if publication.retained {
                "download"
            } else {
                "filter"
            }),
        ),
        (
            "retention_outcome",
            json!(if publication.retained {
                "saved"
            } else {
                "filtered"
            }),
        ),
        ("filename", json!(publication.filename)),
        ("source_username", json!(context.username)),
        (
            "response_content_type",
            json!(context.response_content_type),
        ),
        ("file_mtime_ns", json!(publication.mtime_ns)),
        ("source_host", json!(context.source_host)),
        ("source_path", json!(context.source_path)),
        ("source_url_sha256", json!(context.source_url_sha256)),
        ("response_content_length", data["byte_size"].clone()),
        ("observed_at", json!(now)),
        (
            "deleted_at",
            json!(if publication.retained {
                None
            } else {
                Some(now)
            }),
        ),
        ("catalog_media_object_id", json!(catalog.media_object_id)),
        ("catalog_source_record_id", json!(catalog.source_record_id)),
        (
            "catalog_media_source_link_id",
            json!(catalog.media_source_link_id),
        ),
        ("catalog_file_instance_id", json!(catalog.file_instance_id)),
        (
            "catalog_provenance_event_id",
            json!(catalog.provenance_event_id),
        ),
    ] {
        data[key] = value;
    }
    let version: i64 = sqlx::query_scalar(include_str!(
        "../../sql/compact/asset_history/append_file_version.sql"
    ))
    .bind(&data)
    .fetch_one(&mut *connection)
    .await
    .map_err(crate::database_error)?;
    let event = json!({"asset_id":context.asset_id,"attempt_id":attempt_id,"file_version_id":version,"detection_run_id":context.task_id,"origin":CLIENT_EXECUTION,"result":required(detection,"decision")?,"confidence":Value::Null,"policy":context.uncertain_policy,"action":publication.action,"detector_name":attribution.tool,"detector_version":attribution.version,"config_fingerprint":attribution.fingerprint,"model_evidence_json":canonical::to_string(detection)?,"error_type":if detection["had_error"]==true{Some("DetectorError")}else{None},"error_message":detection["decode_error"],"duration_ms":detection["duration_ms"],"file_sha256":data["sha256"],"file_sha512":data["sha512"],"file_blake3":data["blake3"],"file_hash_completeness":"complete_triple_hash","file_byte_size":data["byte_size"],"started_at":detection["started_at"].as_str().unwrap_or(now),"finished_at":now,"created_at":now,"catalog_analysis_event_id":catalog.analysis_event_id,"catalog_media_object_id":catalog.media_object_id,"catalog_source_record_id":catalog.source_record_id,"catalog_media_source_link_id":catalog.media_source_link_id,"catalog_file_instance_id":catalog.file_instance_id});
    sqlx::query(include_str!(
        "../../sql/compact/asset_history/append_detection_event.sql"
    ))
    .bind(event)
    .execute(&mut *connection)
    .await
    .map_err(crate::database_error)?;
    if publication.retained {
        sqlx::query(statements::PUBLISH)
            .bind(context.asset_id)
            .bind(attempt_id)
            .bind(publication.filename)
            .bind(required(&data, "sha256")?)
            .bind(required(&data, "sha512")?)
            .bind(required(&data, "blake3")?)
            .bind(data["byte_size"].as_i64())
            .bind(now)
            .execute(&mut *connection)
            .await
            .map_err(crate::database_error)?;
    }
    if sqlx::query(statements::KEEP_COLLECTED)
        .bind(context.asset_id)
        .bind(catalog.media_object_id)
        .bind(publication.retained)
        .bind(now)
        .execute(&mut *connection)
        .await
        .map_err(crate::database_error)?
        .rows_affected()
        > 0
    {
        return Ok(version);
    }
    for (key, value) in [
        (
            "status",
            json!(if publication.retained {
                "saved"
            } else {
                "filtered"
            }),
        ),
        ("detection_result", detection["decision"].clone()),
        ("detector_name", json!(attribution.tool)),
        ("detector_version", json!(attribution.version)),
        ("detection_config_version", json!(attribution.fingerprint)),
        ("downloaded_at", json!(now)),
        ("completed_at", json!(now)),
        (
            "last_verified_at",
            json!(if detection["verification_origin"] == "client_reported" {
                None
            } else {
                Some(now)
            }),
        ),
        ("updated_at", json!(now)),
    ] {
        data[key] = value;
    }
    sqlx::query(include_str!(
        "../../sql/compact/asset_history/refresh_asset_projection.sql"
    ))
    .bind(data)
    .bind(context.asset_id)
    .execute(&mut *connection)
    .await
    .map_err(crate::database_error)?;
    Ok(version)
}
