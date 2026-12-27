-- Fresh-only records in the existing tables. No archive authorization.
INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at)
SELECT -2,'migration','source_sequences',1,jsonb_object_agg(counter,0),'migration',transaction_timestamp()
FROM unnest(ARRAY[
 'instagram_ingest.scan_runs_id_seq','instagram_ingest.asset_attempts_id_seq',
 'instagram_ingest.asset_file_versions_id_seq','instagram_ingest.asset_publications_id_seq',
 'instagram_ingest.detection_events_id_seq','media_catalog.analysis_events_id_seq',
 'media_catalog.media_source_links_id_seq','media_catalog.provenance_events_id_seq',
 'media_catalog.source_records_id_seq','instagram_control.config_revisions_revision_no_seq',
 'instagram_control.processing_events_id_seq','instagram_control.audit_events_id_seq']) counter;
INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at,active)
VALUES(-1,'scheduler','cursor',1,'{"singleton":true,"last_profile_id":null,"last_job_id":null}',
 'migration',transaction_timestamp(),true);
INSERT INTO library.storage_roots(location_key,location_kind,display_name,created_at)
VALUES('archive','network_archive','Photo archive',transaction_timestamp()::text);
