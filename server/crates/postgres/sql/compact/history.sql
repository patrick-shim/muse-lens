-- Restricted to the reviewed existing tables. Call inside a transaction.
CREATE INDEX fact_revisions ON library.events(event_type, (source_key::jsonb ->> 0), id DESC)
 WHERE event_type IN ('discovery_revision','observed_post_revision','file_version_revision','archive_publication_revision');
CREATE FUNCTION library.fact_detail(t text, k text) RETURNS jsonb LANGUAGE sql STABLE
SET search_path=pg_catalog AS $$
 SELECT coalesce((SELECT detail FROM library.events
    WHERE event_type=t||'_revision' AND source_key::jsonb->>0=k
      AND event_type IN ('discovery_revision','observed_post_revision','file_version_revision','archive_publication_revision')
    ORDER BY id DESC LIMIT 1), (SELECT detail FROM library.events WHERE event_type=t AND source_key=k))
$$;
CREATE FUNCTION library.append_fact(t text,k text,patch jsonb) RETURNS bigint LANGUAGE plpgsql
SET search_path=pg_catalog AS $$
DECLARE base library.events%ROWTYPE; prior bigint; old_detail jsonb; next_id bigint;
BEGIN
 IF current_setting('transaction_isolation')<>'read committed' OR jsonb_typeof(patch) IS DISTINCT FROM 'object'
 OR t NOT IN ('discovery','observed_post','file_version','archive_publication')
 OR patch ?| ARRAY['id','job_id','asset_id','scan_id','task_id','receipt_id','file_id','profile_id','post_id','pass_number','upload_id','location_id']
 THEN RAISE EXCEPTION 'Invalid revision'; END IF;
 SELECT * INTO STRICT base FROM library.events WHERE event_type=t AND source_key=k FOR UPDATE;
 SELECT id,detail INTO prior,old_detail FROM library.events
  WHERE event_type=t||'_revision' AND source_key::jsonb->>0=k
    AND event_type IN ('discovery_revision','observed_post_revision','file_version_revision','archive_publication_revision')
  ORDER BY id DESC LIMIT 1;
 IF NOT FOUND THEN prior:=base.id; old_detail:=base.detail; END IF;
 IF old_detail=old_detail||patch THEN RETURN prior; END IF;
 INSERT INTO library.events(event_type,source_key,occurred_at,actor,job_id,run_id,profile_id,post_id,
    asset_id,receipt_id,file_id,location_id,task_id,scan_id,pass_number,sequence,detail)
 VALUES(t||'_revision',jsonb_build_array(k,prior)::text,clock_timestamp(),base.actor,base.job_id,base.run_id,
    base.profile_id,base.post_id,base.asset_id,base.receipt_id,base.file_id,base.location_id,base.task_id,
    base.scan_id,base.pass_number,base.sequence,old_detail||patch) RETURNING id INTO next_id;
 RETURN next_id;
END $$;
CREATE FUNCTION library.next_history_id(counter text) RETURNS bigint LANGUAGE plpgsql
SET search_path=pg_catalog AS $$
DECLARE n bigint;
BEGIN
 IF counter NOT IN ('instagram_ingest.scan_runs_id_seq','instagram_ingest.asset_attempts_id_seq',
   'instagram_ingest.asset_file_versions_id_seq','instagram_ingest.asset_publications_id_seq',
   'instagram_ingest.detection_events_id_seq','media_catalog.analysis_events_id_seq',
   'media_catalog.media_source_links_id_seq','media_catalog.provenance_events_id_seq',
   'media_catalog.source_records_id_seq','instagram_control.config_revisions_revision_no_seq',
   'instagram_control.processing_events_id_seq','instagram_control.audit_events_id_seq')
 THEN RAISE EXCEPTION 'Unsupported allocation'; END IF;
 UPDATE library.settings SET document=jsonb_set(document,ARRAY[counter],
   to_jsonb(coalesce((document->>counter)::bigint,0)+1),false)
 WHERE category='migration' AND name='source_sequences' AND id=-2 AND document ? counter
 RETURNING (document->>counter)::bigint INTO STRICT n;
 RETURN n;
END $$;
REVOKE EXECUTE ON FUNCTION library.fact_detail(text,text),library.append_fact(text,text,jsonb),
 library.next_history_id(text) FROM PUBLIC;
