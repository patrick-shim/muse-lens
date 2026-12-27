-- Reserve the portable directory before touching archive bytes. No extra ledger.
-- Only what is there now or still open counts: present photos, open moves and other
-- publications in progress. A name that was used in the past is free.
CREATE INDEX publication_folder ON library.events
 ((detail->>'storage_location_key'),library.portable_key(coalesce(detail->>'relative_directory','')) COLLATE "C")
 WHERE event_type='archive_publication';
CREATE INDEX retained_folder ON library.photo_locations
 (storage_location_key,library.portable_key(coalesce(relative_directory,'')) COLLATE "C") WHERE state='retained';
CREATE FUNCTION library.reserve_publication() RETURNS trigger LANGUAGE plpgsql
SET search_path=pg_catalog AS $$
DECLARE candidate jsonb:=NEW.detail; own_key text; base jsonb; reserved jsonb; prior jsonb; folder text; other record;
BEGIN
 IF NEW.event_type NOT IN ('archive_publication','archive_publication_revision') THEN RETURN NEW; END IF;
 own_key:=CASE WHEN NEW.event_type='archive_publication' THEN NEW.source_key ELSE NEW.source_key::jsonb->>0 END;
 IF NEW.event_type='archive_publication_revision' THEN
   SELECT detail INTO STRICT base FROM library.events WHERE event_type='archive_publication' AND source_key=own_key FOR UPDATE;
   -- Root, folder and bytes are immutable. A filename may be selected before
   -- reservation; once publishing/committed was ever observed it stays frozen.
   IF (candidate->'id',candidate->'upload_id',candidate->'storage_location_key',candidate->'relative_directory',candidate->'byte_size',candidate->'sha256',candidate->'sha512',candidate->'blake3')
      IS DISTINCT FROM (base->'id',base->'upload_id',base->'storage_location_key',base->'relative_directory',base->'byte_size',base->'sha256',base->'sha512',base->'blake3')
   THEN RAISE EXCEPTION 'Publication identity is immutable' USING ERRCODE='23505'; END IF;
   IF base->>'state' IN ('publishing','committed') THEN reserved:=base;
   ELSE
     SELECT detail INTO reserved FROM library.events
     WHERE event_type='archive_publication_revision' AND source_key::jsonb->>0=own_key
       AND detail->>'state' IN ('publishing','committed') ORDER BY id LIMIT 1;
   END IF;
   IF reserved IS NOT NULL AND candidate->'filename' IS DISTINCT FROM reserved->'filename'
   THEN RAISE EXCEPTION 'Reserved publication filename is immutable' USING ERRCODE='23505'; END IF;
 END IF;
 IF candidate->>'state' NOT IN ('publishing','committed') THEN RETURN NEW; END IF;
 IF current_setting('transaction_isolation')<>'read committed' OR
    coalesce(candidate->>'storage_location_key','')='' OR coalesce(candidate->>'filename','')='' OR
    candidate->>'byte_size' IS NULL OR candidate->>'sha256' IS NULL OR candidate->>'sha512' IS NULL OR candidate->>'blake3' IS NULL
 THEN RAISE EXCEPTION 'Invalid archive reservation'; END IF;
 IF NOT EXISTS(SELECT FROM library.storage_roots WHERE location_key=candidate->>'storage_location_key')
 THEN RAISE EXCEPTION 'Unknown archive root'; END IF;
 folder:=library.portable_key(coalesce(candidate->>'relative_directory',''));
 PERFORM pg_advisory_xact_lock(hashtextextended(jsonb_build_array(candidate->>'storage_location_key',folder)::text,1));
 FOR other IN
   SELECT library.fact_detail('archive_publication',source_key) AS fact
   FROM library.events WHERE event_type='archive_publication' AND source_key<>own_key
    AND detail->>'storage_location_key'=candidate->>'storage_location_key'
    AND library.portable_key(coalesce(detail->>'relative_directory','')) COLLATE "C"=folder
 LOOP
   prior:=other.fact;
   IF prior->>'state'='publishing' AND
      ((prior->>'relative_directory') COLLATE "C" IS DISTINCT FROM (candidate->>'relative_directory') COLLATE "C" OR
       (library.portable_key(prior->>'filename') COLLATE "C"=library.portable_key(candidate->>'filename') COLLATE "C" AND
        (prior->>'relative_directory',prior->>'filename',(prior->>'byte_size')::bigint,prior->>'sha256',prior->>'sha512',prior->>'blake3') IS DISTINCT FROM
        (candidate->>'relative_directory',candidate->>'filename',(candidate->>'byte_size')::bigint,candidate->>'sha256',candidate->>'sha512',candidate->>'blake3')))
   THEN RAISE EXCEPTION 'Archive publication destination is reserved' USING ERRCODE='23505'; END IF;
 END LOOP;
 IF EXISTS(SELECT FROM library.photo_locations f JOIN library.photos p ON p.id=f.file_id
   WHERE f.state='retained' AND f.storage_location_key=candidate->>'storage_location_key'
    AND library.portable_key(coalesce(f.relative_directory,'')) COLLATE "C"=folder
    AND (f.relative_directory COLLATE "C" IS DISTINCT FROM (candidate->>'relative_directory') COLLATE "C" OR
      (library.portable_key(f.filename) COLLATE "C"=library.portable_key(candidate->>'filename') COLLATE "C" AND
       (f.relative_directory,f.filename::text,p.byte_size,p.sha256::text,p.sha512::text,p.blake3::text) IS DISTINCT FROM
       (candidate->>'relative_directory',candidate->>'filename',(candidate->>'byte_size')::bigint,candidate->>'sha256',candidate->>'sha512',candidate->>'blake3'))))
 THEN RAISE EXCEPTION 'Retained archive destination is reserved' USING ERRCODE='23505'; END IF;
 -- A file whose name differs only in case or Unicode form from another one, see tables.sql.
 IF EXISTS(SELECT FROM library.photo_locations WHERE state='conflicting' AND storage_location_key=candidate->>'storage_location_key'
   AND library.portable_key(relative_path) COLLATE "C"=library.portable_path(candidate->>'relative_directory',candidate->>'filename') COLLATE "C")
   -- Its own exact file with these bytes, see above.
   AND NOT EXISTS(SELECT FROM library.photo_locations WHERE state='retained' AND storage_location_key=candidate->>'storage_location_key'
    AND library.portable_key(relative_path) COLLATE "C"=library.portable_path(candidate->>'relative_directory',candidate->>'filename') COLLATE "C")
 THEN RAISE EXCEPTION 'Several files have this name' USING ERRCODE='23505'; END IF;
 IF EXISTS(SELECT FROM library.processing_tasks t CROSS JOIN LATERAL (VALUES(t.details->'from'),(t.details->'to')) end_of(path)
   WHERE t.kind='move' AND t.state IN ('waiting','processing') AND t.details->>'storage_location_key'=candidate->>'storage_location_key'
    AND library.portable_path(path->>'folder',path->>'name') COLLATE "C"
      =library.portable_path(candidate->>'relative_directory',candidate->>'filename') COLLATE "C")
 THEN RAISE EXCEPTION 'A file is being moved from or to this name' USING ERRCODE='23505'; END IF;
 RETURN NEW;
END $$;
REVOKE EXECUTE ON FUNCTION library.reserve_publication() FROM PUBLIC;
CREATE TRIGGER reserve_publication BEFORE INSERT ON library.events
 FOR EACH ROW WHEN (NEW.event_type IN ('archive_publication','archive_publication_revision'))
 EXECUTE FUNCTION library.reserve_publication();
