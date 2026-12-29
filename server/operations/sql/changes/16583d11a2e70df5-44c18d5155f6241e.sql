-- What is stored under a name now, the publication of a task and the photos without a caption are
-- found by an index instead of reading all that was ever stored. No table, column or row changes.
-- Run by the updater as muselens_migration, with everything stopped. One transaction.
\set ON_ERROR_STOP on
BEGIN;
SET LOCAL search_path=pg_catalog;
SET LOCAL client_min_messages=warning;
SET LOCAL statement_timeout='15min';
SET LOCAL lock_timeout='5s';
SELECT 1/((right(current_database(),4)<>'_dev' OR inet_server_addr() IS NULL)
 AND current_user='muselens_migration' AND session_user=current_user
 AND pg_try_advisory_xact_lock(1144711903::bigint))::int AS admitted \gset
WITH relations AS (
 SELECT c.oid,n.nspname||'.'||c.relname AS name,c.relkind,c.relrowsecurity,c.relforcerowsecurity
 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
 WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND n.nspname NOT LIKE 'pg_toast%'
   AND c.relkind IN ('r','p','S','f','v','m')
), items AS (
 SELECT jsonb_build_array(name,relkind,relrowsecurity,relforcerowsecurity)::text item FROM relations
 UNION ALL SELECT jsonb_build_array(r.name,'column',row_number() OVER(PARTITION BY r.oid ORDER BY a.attnum),a.attname,format_type(a.atttypid,a.atttypmod),
        a.attnotnull,a.attidentity,a.attgenerated,pg_get_expr(d.adbin,d.adrelid))::text
 FROM relations r JOIN pg_attribute a ON a.attrelid=r.oid
 LEFT JOIN pg_attrdef d ON d.adrelid=a.attrelid AND d.adnum=a.attnum WHERE a.attnum>0 AND NOT a.attisdropped
 UNION ALL SELECT jsonb_build_array(r.name,'constraint',k.conname,k.convalidated,pg_get_constraintdef(k.oid))::text
 FROM relations r JOIN pg_constraint k ON k.conrelid=r.oid
 UNION ALL SELECT jsonb_build_array(r.name,'index',pg_get_indexdef(i.indexrelid),i.indisvalid,i.indisready)::text
 FROM relations r JOIN pg_index i ON i.indrelid=r.oid
 UNION ALL SELECT jsonb_build_array(r.name,'trigger',t.tgname,t.tgenabled,pg_get_triggerdef(t.oid))::text
 FROM relations r JOIN pg_trigger t ON t.tgrelid=r.oid WHERE NOT t.tgisinternal
 UNION ALL SELECT jsonb_build_array(r.name,'view',pg_get_viewdef(r.oid))::text FROM relations r WHERE r.relkind='v'
 UNION ALL SELECT jsonb_build_array('function',pg_get_functiondef(p.oid))::text
 FROM pg_proc p WHERE p.pronamespace='library'::regnamespace AND p.prokind='f'
 UNION ALL SELECT jsonb_build_array('domain',t.typname,pg_get_constraintdef(k.oid))::text
 FROM pg_type t JOIN pg_constraint k ON k.contypid=t.oid WHERE t.typnamespace='library'::regnamespace
)
SELECT encode(sha256(convert_to(string_agg(item,E'\n' ORDER BY item COLLATE "C"),'UTF8')),'hex') FROM items \gset before_
SELECT 1/(:'before_encode'='16583d11a2e70df50960e09cf27fa4587aa8d793bf5a5192ebde2ae3ac195146')::int AS known \gset
DROP INDEX library.publication_folder,library.retained_folder;
CREATE INDEX waiting_captions ON library.photos(id)
 WHERE current_caption_id IS NULL AND (person_result IS NULL OR person_result IN ('human','uncertain'));
CREATE INDEX task_publication ON library.events(task_id) WHERE event_type='archive_publication';
CREATE INDEX publishing_names ON library.events
 ((detail->>'storage_location_key'),library.portable_key(coalesce(detail->>'relative_directory','')) COLLATE "C",
  (detail->>'relative_directory') COLLATE "C",library.portable_key(detail->>'filename') COLLATE "C")
 WHERE event_type IN ('archive_publication','archive_publication_revision') AND detail->>'state'='publishing';
CREATE INDEX retained_folder ON library.photo_locations
 (storage_location_key,library.portable_key(coalesce(relative_directory,'')) COLLATE "C",relative_directory COLLATE "C") WHERE state='retained';
CREATE FUNCTION library.publication_of(e library.events) RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE
 RETURN CASE WHEN e.event_type='archive_publication' THEN e.source_key ELSE e.source_key::jsonb->>0 END;
CREATE FUNCTION library.publishing_at(root text, folder text, filename text) RETURNS TABLE(source_key text, fact jsonb)
LANGUAGE sql STABLE SET search_path=pg_catalog AS $$
 SELECT library.publication_of(e),e.detail FROM library.events e
 WHERE e.event_type IN ('archive_publication','archive_publication_revision') AND e.detail->>'state'='publishing'
  AND e.detail->>'storage_location_key'=root
  AND library.portable_key(coalesce(e.detail->>'relative_directory','')) COLLATE "C"=library.portable_key(coalesce(folder,'')) COLLATE "C"
  AND library.portable_key(e.detail->>'filename') COLLATE "C"=library.portable_key(filename) COLLATE "C"
  AND NOT EXISTS(SELECT FROM library.events later WHERE later.event_type='archive_publication_revision'
   AND later.source_key::jsonb->>0=library.publication_of(e) AND later.id>e.id)
$$;
CREATE OR REPLACE FUNCTION library.name_taken(root text, wanted_folder text, wanted_name text, place bigint) RETURNS boolean
LANGUAGE sql STABLE SET search_path=pg_catalog AS $$
 SELECT EXISTS(SELECT FROM library.photo_locations WHERE storage_location_key=root AND id IS DISTINCT FROM place
   AND state='retained' AND library.portable_key(relative_path) COLLATE "C"=library.portable_path(wanted_folder,wanted_name) COLLATE "C")
  OR EXISTS(SELECT FROM library.photo_locations WHERE storage_location_key=root AND id IS DISTINCT FROM place
   AND state='conflicting' AND library.portable_key(relative_path) COLLATE "C"=library.portable_path(wanted_folder,wanted_name) COLLATE "C")
  OR EXISTS(SELECT FROM library.processing_tasks t CROSS JOIN LATERAL (VALUES(details->'from'),(details->'to')) end_of(path)
   WHERE t.kind='move' AND t.state IN ('waiting','processing') AND t.details->>'storage_location_key'=root
    AND (t.details->>'location_id')::bigint IS DISTINCT FROM place
    AND library.portable_path(path->>'folder',path->>'name') COLLATE "C"=library.portable_path(wanted_folder,wanted_name) COLLATE "C")
  OR EXISTS(SELECT FROM library.publishing_at(root,wanted_folder,wanted_name))
$$;
CREATE OR REPLACE FUNCTION library.reserve_publication() RETURNS trigger LANGUAGE plpgsql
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
 IF EXISTS(SELECT FROM library.processing_tasks t CROSS JOIN LATERAL (VALUES(t.details->'from'),(t.details->'to')) end_of(path)
   WHERE t.kind='move' AND t.state IN ('waiting','processing') AND t.details->>'storage_location_key'=root
    AND library.portable_path(path->>'folder',path->>'name') COLLATE "C"
      =library.portable_path(spelled,name) COLLATE "C")
 THEN RAISE EXCEPTION 'A file is being moved from or to this name' USING ERRCODE='23505'; END IF;
 RETURN NEW;
END $$;
REVOKE EXECUTE ON FUNCTION library.publication_of(library.events),library.publishing_at(text,text,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION library.publication_of(library.events),library.publishing_at(text,text,text) TO muselens_runtime;
-- An index on an expression has no statistics until its table is read.
ANALYZE library.photos,library.events,library.photo_locations;
UPDATE library.settings SET document=jsonb_build_object('sha256','44c18d5155f6241eef736d6754f87013d9b85a2c0252f1ec6566808455fa12f8'::text) WHERE id=-3;
WITH relations AS (
 SELECT c.oid,n.nspname||'.'||c.relname AS name,c.relkind,c.relrowsecurity,c.relforcerowsecurity
 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
 WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND n.nspname NOT LIKE 'pg_toast%'
   AND c.relkind IN ('r','p','S','f','v','m')
), items AS (
 SELECT jsonb_build_array(name,relkind,relrowsecurity,relforcerowsecurity)::text item FROM relations
 UNION ALL SELECT jsonb_build_array(r.name,'column',row_number() OVER(PARTITION BY r.oid ORDER BY a.attnum),a.attname,format_type(a.atttypid,a.atttypmod),
        a.attnotnull,a.attidentity,a.attgenerated,pg_get_expr(d.adbin,d.adrelid))::text
 FROM relations r JOIN pg_attribute a ON a.attrelid=r.oid
 LEFT JOIN pg_attrdef d ON d.adrelid=a.attrelid AND d.adnum=a.attnum WHERE a.attnum>0 AND NOT a.attisdropped
 UNION ALL SELECT jsonb_build_array(r.name,'constraint',k.conname,k.convalidated,pg_get_constraintdef(k.oid))::text
 FROM relations r JOIN pg_constraint k ON k.conrelid=r.oid
 UNION ALL SELECT jsonb_build_array(r.name,'index',pg_get_indexdef(i.indexrelid),i.indisvalid,i.indisready)::text
 FROM relations r JOIN pg_index i ON i.indrelid=r.oid
 UNION ALL SELECT jsonb_build_array(r.name,'trigger',t.tgname,t.tgenabled,pg_get_triggerdef(t.oid))::text
 FROM relations r JOIN pg_trigger t ON t.tgrelid=r.oid WHERE NOT t.tgisinternal
 UNION ALL SELECT jsonb_build_array(r.name,'view',pg_get_viewdef(r.oid))::text FROM relations r WHERE r.relkind='v'
 UNION ALL SELECT jsonb_build_array('function',pg_get_functiondef(p.oid))::text
 FROM pg_proc p WHERE p.pronamespace='library'::regnamespace AND p.prokind='f'
 UNION ALL SELECT jsonb_build_array('domain',t.typname,pg_get_constraintdef(k.oid))::text
 FROM pg_type t JOIN pg_constraint k ON k.contypid=t.oid WHERE t.typnamespace='library'::regnamespace
)
SELECT encode(sha256(convert_to(string_agg(item,E'\n' ORDER BY item COLLATE "C"),'UTF8')),'hex') FROM items \gset after_
SELECT 1/(:'after_encode'='44c18d5155f6241eef736d6754f87013d9b85a2c0252f1ec6566808455fa12f8')::int AS reached \gset
COMMIT;
