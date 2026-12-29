-- Reserve the portable directory before touching archive bytes. No extra ledger.
-- Only what is there now or still open counts: present photos, open moves and other
-- publications in progress. A name that was used in the past is free.
-- `relative_directory` stands in both so that another spelling of a folder is found without
-- reading every photo that was ever stored in it.
CREATE INDEX publishing_names ON library.events
 ((detail->>'storage_location_key'),library.portable_key(coalesce(detail->>'relative_directory','')) COLLATE "C",
  (detail->>'relative_directory') COLLATE "C",library.portable_key(detail->>'filename') COLLATE "C")
 WHERE event_type IN ('archive_publication','archive_publication_revision') AND detail->>'state'='publishing';
CREATE INDEX retained_folder ON library.photo_locations
 (storage_location_key,library.portable_key(coalesce(relative_directory,'')) COLLATE "C",relative_directory COLLATE "C") WHERE state='retained';
CREATE FUNCTION library.reserve_publication() RETURNS trigger LANGUAGE plpgsql
SET search_path=pg_catalog AS $$
DECLARE candidate jsonb:=NEW.detail; own_key text; base jsonb; reserved jsonb; root text; folder text; spelled text; name text;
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
 root:=candidate->>'storage_location_key'; spelled:=candidate->>'relative_directory'; name:=candidate->>'filename';
 IF NOT EXISTS(SELECT FROM library.storage_roots WHERE location_key=root)
 THEN RAISE EXCEPTION 'Unknown archive root'; END IF;
 folder:=library.portable_key(coalesce(spelled,''));
 PERFORM pg_advisory_xact_lock(hashtextextended(jsonb_build_array(root,folder)::text,1));
 -- The folder in another spelling, or the name with other bytes.
 IF EXISTS(SELECT FROM library.events e
   WHERE e.event_type IN ('archive_publication','archive_publication_revision') AND e.detail->>'state'='publishing'
    AND e.detail->>'storage_location_key'=root
    AND library.portable_key(coalesce(e.detail->>'relative_directory','')) COLLATE "C"=folder
    AND ((e.detail->>'relative_directory') COLLATE "C"<spelled OR (e.detail->>'relative_directory') COLLATE "C">spelled
     OR (spelled IS NOT NULL AND e.detail->>'relative_directory' IS NULL) OR (spelled IS NULL AND e.detail->>'relative_directory' IS NOT NULL))
    AND library.publication_of(e)<>own_key
    AND library.fact_detail('archive_publication',library.publication_of(e))->>'state'='publishing')
  OR EXISTS(SELECT FROM library.publishing_at(root,spelled,name) p WHERE p.source_key<>own_key
    AND (p.fact->>'filename',(p.fact->>'byte_size')::bigint,p.fact->>'sha256',p.fact->>'sha512',p.fact->>'blake3') IS DISTINCT FROM
     (name,(candidate->>'byte_size')::bigint,candidate->>'sha256',candidate->>'sha512',candidate->>'blake3'))
 THEN RAISE EXCEPTION 'Archive publication destination is reserved' USING ERRCODE='23505'; END IF;
 IF EXISTS(SELECT FROM library.photo_locations f
   WHERE f.state='retained' AND f.storage_location_key=root AND library.portable_key(coalesce(f.relative_directory,'')) COLLATE "C"=folder
    AND (f.relative_directory COLLATE "C"<spelled OR f.relative_directory COLLATE "C">spelled
     OR (spelled IS NOT NULL AND f.relative_directory IS NULL) OR (spelled IS NULL AND f.relative_directory IS NOT NULL)))
  OR EXISTS(SELECT FROM library.photo_locations f JOIN library.photos p ON p.id=f.file_id
   WHERE f.state='retained' AND f.storage_location_key=root
    AND library.portable_key(f.relative_path) COLLATE "C"=library.portable_path(spelled,name) COLLATE "C"
    AND (f.filename::text,p.byte_size,p.sha256::text,p.sha512::text,p.blake3::text) IS DISTINCT FROM
     (name,(candidate->>'byte_size')::bigint,candidate->>'sha256',candidate->>'sha512',candidate->>'blake3'))
 THEN RAISE EXCEPTION 'Retained archive destination is reserved' USING ERRCODE='23505'; END IF;
 -- A file whose name differs only in case or Unicode form from another one, see tables.sql.
 IF EXISTS(SELECT FROM library.photo_locations WHERE state='conflicting' AND storage_location_key=root
   AND library.portable_key(relative_path) COLLATE "C"=library.portable_path(spelled,name) COLLATE "C")
   -- Its own exact file with these bytes, see above.
   AND NOT EXISTS(SELECT FROM library.photo_locations WHERE state='retained' AND storage_location_key=root
    AND library.portable_key(relative_path) COLLATE "C"=library.portable_path(spelled,name) COLLATE "C")
 THEN RAISE EXCEPTION 'Several files have this name' USING ERRCODE='23505'; END IF;
 IF EXISTS(SELECT FROM library.moving_at(root,spelled,name))
 THEN RAISE EXCEPTION 'A file is being moved from or to this name' USING ERRCODE='23505'; END IF;
 RETURN NEW;
END $$;
REVOKE EXECUTE ON FUNCTION library.reserve_publication() FROM PUBLIC;
CREATE TRIGGER reserve_publication BEFORE INSERT ON library.events
 FOR EACH ROW WHEN (NEW.event_type IN ('archive_publication','archive_publication_revision'))
 EXECUTE FUNCTION library.reserve_publication();
