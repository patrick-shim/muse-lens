-- Add to either a fresh or a changed installation, before admission.
CREATE UNIQUE INDEX job_event_id ON library.events (((detail->>'event_id')::uuid)) WHERE event_type='job';
CREATE UNIQUE INDEX desktop_name ON library.clients(name) WHERE kind='desktop';
CREATE UNIQUE INDEX policy_digest ON library.settings(document_sha256) WHERE category='policy' AND name='download';
CREATE UNIQUE INDEX source_identity ON library.events ((detail->>'source_system'),(detail->>'source_account'),
 (detail->>'external_collection'),(detail->>'external_item'),(detail->>'external_asset')) WHERE event_type='source';
CREATE UNIQUE INDEX link_identity ON library.events(file_id,((detail->>'source_record_id')::bigint),(detail->>'relationship'))
 WHERE event_type='file_source';
CREATE FUNCTION library.activate_policy(revision bigint,actor text) RETURNS void LANGUAGE plpgsql
SET search_path=pg_catalog AS $$
BEGIN
 PERFORM pg_advisory_xact_lock(1144711904);
 PERFORM 1 FROM library.settings WHERE id=revision AND category='policy' AND name='download' AND schema_version IN (4,5) FOR UPDATE;
 IF NOT FOUND THEN RAISE EXCEPTION 'Unknown policy'; END IF;
 UPDATE library.settings SET active=false WHERE category='policy' AND name='download' AND active AND id<>revision;
 UPDATE library.settings SET active=true,activated_at=clock_timestamp(),activated_by=actor WHERE id=revision;
END $$;
REVOKE EXECUTE ON FUNCTION library.activate_policy(bigint,text) FROM PUBLIC;
