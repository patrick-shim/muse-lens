-- Asking for thousands of moves takes as long for the last one as for the first, files may leave the
-- trash for good, and no address stays in a view. No table, column or row changes.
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
SELECT 1/(:'before_encode'='44c18d5155f6241eef736d6754f87013d9b85a2c0252f1ec6566808455fa12f8')::int AS known \gset
CREATE INDEX photo_moves ON library.processing_tasks(file_id) WHERE kind='move';
CREATE FUNCTION library.moving_place(kind text, state text, details jsonb) RETURNS bigint LANGUAGE sql IMMUTABLE PARALLEL SAFE
 RETURN CASE WHEN kind='move' AND state IN ('waiting','processing') THEN (details->>'location_id')::bigint END;
CREATE FUNCTION library.moving_name(kind text, state text, details jsonb, way text) RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE
 RETURN CASE WHEN kind='move' AND state IN ('waiting','processing') THEN
  (details->>'storage_location_key')||chr(10)||library.portable_path(details->way->>'folder',details->way->>'name') END;
CREATE UNIQUE INDEX moving_place ON library.processing_tasks(library.moving_place(kind,state,details))
 WHERE library.moving_place(kind,state,details) IS NOT NULL;
CREATE INDEX moving_from ON library.processing_tasks(library.moving_name(kind,state,details,'from') COLLATE "C")
 WHERE library.moving_name(kind,state,details,'from') IS NOT NULL;
CREATE INDEX moving_to ON library.processing_tasks(library.moving_name(kind,state,details,'to') COLLATE "C")
 WHERE library.moving_name(kind,state,details,'to') IS NOT NULL;
CREATE FUNCTION library.moving_at(root text, folder text, filename text) RETURNS SETOF bigint
LANGUAGE sql STABLE SET search_path=pg_catalog AS $$
 SELECT library.moving_place(kind,state,details) FROM library.processing_tasks
  WHERE library.moving_name(kind,state,details,'from') COLLATE "C"=root||chr(10)||library.portable_path(folder,filename)
 UNION ALL SELECT library.moving_place(kind,state,details) FROM library.processing_tasks
  WHERE library.moving_name(kind,state,details,'to') COLLATE "C"=root||chr(10)||library.portable_path(folder,filename)
$$;
CREATE OR REPLACE FUNCTION library.name_taken(root text, wanted_folder text, wanted_name text, place bigint) RETURNS boolean
LANGUAGE sql STABLE SET search_path=pg_catalog AS $$
 SELECT EXISTS(SELECT FROM library.photo_locations WHERE storage_location_key=root AND id IS DISTINCT FROM place
   AND state='retained' AND library.portable_key(relative_path) COLLATE "C"=library.portable_path(wanted_folder,wanted_name) COLLATE "C")
  OR EXISTS(SELECT FROM library.photo_locations WHERE storage_location_key=root AND id IS DISTINCT FROM place
   AND state='conflicting' AND library.portable_key(relative_path) COLLATE "C"=library.portable_path(wanted_folder,wanted_name) COLLATE "C")
  OR EXISTS(SELECT FROM library.moving_at(root,wanted_folder,wanted_name) other WHERE other IS DISTINCT FROM place)
  OR EXISTS(SELECT FROM library.publishing_at(root,wanted_folder,wanted_name))
$$;
CREATE OR REPLACE FUNCTION library.request_move(place bigint, why text, wanted_folder text, wanted_name text, who text, last boolean)
RETURNS uuid LANGUAGE plpgsql SET search_path=pg_catalog AS $$
DECLARE l library.photo_locations%ROWTYPE; job library.processing_tasks%ROWTYPE; made uuid;
BEGIN
 IF why IS NULL OR why NOT IN ('standard_name','trash','restore','delete') OR current_setting('transaction_isolation')<>'read committed'
 THEN RAISE EXCEPTION 'Invalid move'; END IF;
 -- The order of locks is folder, photo, place, as in a publication. The photo is locked
 -- so that two windows cannot count each other's copy.
 IF why IN ('standard_name','restore') THEN
  PERFORM library.lock_folder(storage_location_key,wanted_folder) FROM library.photo_locations WHERE id=place;
 END IF;
 PERFORM FROM library.photos p WHERE p.id=(SELECT file_id FROM library.photo_locations WHERE id=place) FOR NO KEY UPDATE;
 SELECT * INTO STRICT l FROM library.photo_locations WHERE id=place FOR UPDATE;
 SELECT * INTO job FROM library.processing_tasks WHERE library.moving_place(kind,state,details)=place;
 IF FOUND THEN
  IF job.details->>'reason'=why AND (why IN ('trash','delete')
    OR (job.details->'to'->>'folder',job.details->'to'->>'name')=(coalesce(wanted_folder,''),wanted_name)) THEN
   -- The owner says now that the last one may go too.
   UPDATE library.processing_tasks SET details=details||'{"last":true}'
    WHERE id=job.id AND state='waiting' AND last AND NOT (details->>'last')::boolean;
   RETURN job.id;
  END IF;
  RAISE EXCEPTION 'Another change of this file is open' USING ERRCODE='23505';
 END IF;
 IF NOT ((why IN ('restore','delete') AND l.state='trashed') OR (why='trash' AND l.state IN ('retained','conflicting'))
  OR (why='standard_name' AND l.state='retained')) THEN RAISE EXCEPTION 'The file is not there' USING ERRCODE='55000'; END IF;
 IF why='trash' THEN
  IF NOT last AND NOT library.other_copy(place) THEN RETURN NULL; END IF;
  wanted_folder:='.muselens-trash'; wanted_name:=place::text;
 ELSIF why='delete' THEN
  -- It goes nowhere. What it was called stays in its record.
  wanted_folder:=l.relative_directory; wanted_name:=l.filename;
 ELSE
  IF library.name_taken(l.storage_location_key,wanted_folder,wanted_name,place) OR EXISTS(SELECT FROM library.photo_locations o
    WHERE o.storage_location_key=l.storage_location_key AND o.state='retained' AND o.id<>place
     AND library.portable_key(coalesce(o.relative_directory,'')) COLLATE "C"=library.portable_key(coalesce(wanted_folder,'')) COLLATE "C"
     AND coalesce(o.relative_directory,'') COLLATE "C"<>coalesce(wanted_folder,'') COLLATE "C")
  THEN RAISE EXCEPTION 'The name is taken' USING ERRCODE='23505'; END IF;
 END IF;
 INSERT INTO library.processing_tasks(kind,state,file_id,requested_by,details) VALUES('move','waiting',l.file_id,who,
  jsonb_build_object('reason',why,'location_id',place,'storage_location_key',l.storage_location_key,'last',last,'step','intent',
   'from',jsonb_build_object('folder',coalesce(l.relative_directory,''),'name',l.filename),
   'to',jsonb_build_object('folder',coalesce(wanted_folder,''),'name',wanted_name))) RETURNING id INTO made;
 RETURN made;
END $$;
CREATE OR REPLACE FUNCTION library.other_copy(place bigint) RETURNS boolean LANGUAGE sql STABLE SET search_path=pg_catalog AS $$
 SELECT EXISTS(SELECT FROM library.photo_locations l JOIN library.photo_locations o ON o.file_id=l.file_id AND o.id<>l.id
  JOIN library.storage_roots r ON r.location_key=o.storage_location_key AND r.archive_uuid IS NOT NULL AND r.enabled
  WHERE l.id=place AND o.state IN ('retained','conflicting') AND o.absent_at IS NULL AND o.verified_at IS NOT NULL
   AND (o.storage_location_key<>l.storage_location_key
    OR library.portable_key(o.relative_path) COLLATE "C"<>library.portable_key(l.relative_path) COLLATE "C")
   AND NOT EXISTS(SELECT FROM library.processing_tasks t WHERE library.moving_place(t.kind,t.state,t.details)=o.id
    AND t.details->>'reason'='trash'))
$$;
CREATE OR REPLACE FUNCTION library.claim_move(worker uuid, seconds integer) RETURNS SETOF library.processing_tasks LANGUAGE plpgsql
SET search_path=pg_catalog AS $$
DECLARE job library.processing_tasks%ROWTYPE; l library.photo_locations%ROWTYPE; problem text;
BEGIN
 -- The lock of the publication queue.
 PERFORM pg_advisory_xact_lock(1144711905);
 IF EXISTS(SELECT FROM library.processing_tasks WHERE (kind='publish' AND state IN ('leased','processing','publishing'))
  OR (kind='move' AND state='processing' AND lease_expires_at>clock_timestamp())) THEN RETURN; END IF;
 LOOP
  SELECT t.* INTO job FROM library.processing_tasks t JOIN library.storage_roots r ON r.location_key=t.details->>'storage_location_key'
   WHERE t.kind='move' AND t.state IN ('waiting','processing') AND r.enabled AND r.verification_status='healthy'
    -- Finish what was started, also when its root is away, before anything new.
    AND (t.state='processing' OR NOT EXISTS(SELECT FROM library.processing_tasks o WHERE o.kind='move' AND o.state='processing'))
   ORDER BY t.state,t.created_at,t.id LIMIT 1;
  IF NOT FOUND THEN RETURN; END IF;
  -- The photo before its task, as in request_move. It may have changed until then.
  PERFORM FROM library.photos WHERE id=job.file_id FOR NO KEY UPDATE;
  SELECT * INTO job FROM library.processing_tasks WHERE id=job.id AND state=job.state FOR UPDATE;
  CONTINUE WHEN NOT FOUND;
  problem:=NULL;
  IF job.state='waiting' THEN
   SELECT * INTO STRICT l FROM library.photo_locations WHERE id=(job.details->>'location_id')::bigint;
   IF (coalesce(l.relative_directory,''),l.filename::text) IS DISTINCT FROM (job.details->'from'->>'folder',job.details->'from'->>'name')
    OR (job.details->>'reason' IN ('restore','delete'))<>(l.state='trashed') OR l.state NOT IN ('retained','conflicting','trashed')
   THEN problem:='place_changed';
   ELSIF job.details->>'reason'='trash' AND NOT (job.details->>'last')::boolean AND NOT library.other_copy(l.id)
   THEN problem:='last_copy'; END IF;
  END IF;
  IF problem IS NULL THEN
   RETURN QUERY UPDATE library.processing_tasks SET state='processing',worker_id=worker,attempt_number=coalesce(attempt_number,0)+1,
     fence_generation=coalesce(fence_generation,0)+1,lease_expires_at=clock_timestamp()+make_interval(secs=>seconds),
     last_heartbeat_at=clock_timestamp(),started_at=coalesce(started_at,clock_timestamp()) WHERE id=job.id RETURNING *;
   RETURN;
  END IF;
  UPDATE library.processing_tasks SET state='stopped',error_type=problem,finished_at=clock_timestamp() WHERE id=job.id;
 END LOOP;
END $$;
CREATE OR REPLACE FUNCTION library.close_move(job uuid, fence bigint, problem text, last_folder text, last_name text)
RETURNS boolean LANGUAGE plpgsql SET search_path=pg_catalog AS $$
DECLARE t library.processing_tasks%ROWTYPE; place bigint; why text;
BEGIN
 PERFORM FROM library.photos WHERE id=(SELECT file_id FROM library.processing_tasks WHERE id=job) FOR NO KEY UPDATE;
 SELECT * INTO t FROM library.processing_tasks WHERE id=job AND kind='move' AND state='processing' AND fence_generation=fence FOR UPDATE;
 IF NOT FOUND THEN RETURN false; END IF;
 IF problem IS NULL AND last_name IS NULL THEN RAISE EXCEPTION 'A finished move has a target'; END IF;
 place:=(t.details->>'location_id')::bigint; why:=t.details->>'reason';
 IF last_name IS NOT NULL THEN
  UPDATE library.photo_locations SET relative_directory=last_folder,filename=last_name,absent_at=NULL,asked_at=NULL,
   last_seen_at=to_char(clock_timestamp() AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"+00:00"'),
   state=CASE WHEN problem IS NOT NULL THEN state WHEN why='trash' THEN 'trashed' WHEN why='restore' THEN 'retained'
     WHEN why='delete' THEN 'deleted' ELSE state END,
   deleted_at=CASE WHEN problem IS NULL AND why='delete' THEN to_char(clock_timestamp() AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"+00:00"') ELSE deleted_at END
  WHERE id=place;
 END IF;
 UPDATE library.processing_tasks SET state=CASE WHEN problem IS NULL THEN 'done' ELSE 'stopped' END,error_type=problem,
  finished_at=clock_timestamp(),lease_expires_at=NULL WHERE id=job;
 INSERT INTO library.events(event_type,source_key,occurred_at,actor,file_id,location_id,detail)
 VALUES('archive_move',job::text,clock_timestamp(),t.requested_by,t.file_id,place,t.details-ARRAY['step','location_id']
  ||jsonb_build_object('problem',problem,'at',CASE WHEN last_name IS NOT NULL THEN jsonb_build_object('folder',coalesce(last_folder,''),'name',last_name) END));
 RETURN true;
END $$;
CREATE OR REPLACE FUNCTION library.record_paths(places bigint[], folders text[], filenames text[], conflicting boolean[], who text)
RETURNS void LANGUAGE plpgsql SET search_path=pg_catalog AS $$
BEGIN
 IF (cardinality(folders),cardinality(filenames),cardinality(conflicting)) IS DISTINCT FROM (cardinality(places),cardinality(places),cardinality(places))
  OR (SELECT count(DISTINCT p) FROM unnest(places) p) IS DISTINCT FROM cardinality(places)
 THEN RAISE EXCEPTION 'Invalid paths'; END IF;
 PERFORM FROM library.photos WHERE id IN (SELECT file_id FROM library.photo_locations WHERE id=ANY(places)) ORDER BY id FOR NO KEY UPDATE;
 PERFORM FROM library.photo_locations WHERE id=ANY(places) ORDER BY id FOR UPDATE;
 IF (SELECT count(*) FROM library.photo_locations WHERE id=ANY(places) AND state IN ('retained','conflicting'))<>cardinality(places)
  OR EXISTS(SELECT FROM library.processing_tasks WHERE library.moving_place(kind,state,details)=ANY(places))
 THEN RAISE EXCEPTION 'A file changed meanwhile' USING ERRCODE='55000'; END IF;
 INSERT INTO library.events(event_type,source_key,occurred_at,actor,file_id,location_id,detail)
 SELECT 'place_moved',gen_random_uuid()::text,clock_timestamp(),who,l.file_id,l.id,jsonb_build_object(
  'from',jsonb_build_object('folder',coalesce(l.relative_directory,''),'name',l.filename),
  'to',jsonb_build_object('folder',coalesce(n.folder,''),'name',n.filename))
 FROM unnest(places,folders,filenames) n(id,folder,filename) JOIN library.photo_locations l ON l.id=n.id
 WHERE (coalesce(l.relative_directory,''),l.filename::text) IS DISTINCT FROM (coalesce(n.folder,''),n.filename);
 -- live_name is checked row by row. Step aside first, under names no photo can have.
 UPDATE library.photo_locations SET filename='.muselens-moving-'||id WHERE id=ANY(places);
 UPDATE library.photo_locations l SET relative_directory=n.folder,filename=n.filename,absent_at=NULL,asked_at=NULL,
  state=CASE WHEN n.conflicts THEN 'conflicting' ELSE 'retained' END
 FROM unnest(places,folders,filenames,conflicting) n(id,folder,filename,conflicts) WHERE l.id=n.id;
END $$;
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
 IF EXISTS(SELECT FROM library.moving_at(root,spelled,name))
 THEN RAISE EXCEPTION 'A file is being moved from or to this name' USING ERRCODE='23505'; END IF;
 RETURN NEW;
END $$;
CREATE OR REPLACE VIEW library.photo_library WITH (security_barrier=true) AS
SELECT p.id AS file_id, loc.filename, loc.relative_path, loc.mac_path, loc.windows_path,
       loc.linux_path, loc.locations, src.sources, src.downloaded_at, loc.verified_at,
       loc.archive_status, p.byte_size, p.sha256, p.sha512, p.blake3, p.hash_completeness,
       p.detected_mime_type,p.image_format,p.pixel_width,p.pixel_height,
       p.display_width,p.display_height,p.color_mode,p.bits_per_channel,
       p.has_alpha,p.frame_count,p.is_animated,p.exif_present,p.exif_orientation,
       p.exif_sha256,p.icc_profile_sha256,p.metadata_extractor,p.metadata_extractor_version,
       p.person_result,p.person_confidence,p.person_policy,p.person_checked_at,
       c.id AS caption_id,c.caption,c.origin AS caption_origin,c.provider,c.model,
       c.prompt_revision,c.created_at AS captioned_at,p.created_at,p.first_observed_at,
       h.phash,h.dhash,h.ahash,h.hash_profile
FROM library.photos p
CROSS JOIN LATERAL (
    SELECT (array_agg(filename ORDER BY location_id))[1] AS filename,
           (array_agg(relative_path ORDER BY location_id))[1] AS relative_path,
           (array_agg(mac_path ORDER BY location_id))[1] AS mac_path,
           (array_agg(windows_path ORDER BY location_id))[1] AS windows_path,
           (array_agg(linux_path ORDER BY location_id))[1] AS linux_path,
           (array_agg(verified_at ORDER BY location_id))[1] AS verified_at,
           (array_agg(archive_status ORDER BY location_id))[1] AS archive_status,
           jsonb_agg(to_jsonb(paths) ORDER BY location_id) AS locations
    FROM (
        SELECT l.id AS location_id,l.storage_location_key,r.archive_uuid,
               l.filename,l.relative_path,l.state,l.verified_at,
               r.verification_status AS archive_status,
               r.mac_root||'/'||l.relative_path AS mac_path,
               r.linux_root||'/'||l.relative_path AS linux_path,
               r.windows_root||chr(92)||replace(l.relative_path,'/',chr(92)) AS windows_path
        FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
        WHERE l.file_id=p.id AND l.state IN ('retained','conflicting') AND r.enabled
    ) paths HAVING count(*)>0
) loc
CROSS JOIN LATERAL (
    SELECT max(a.downloaded_at) AS downloaded_at,
        coalesce(jsonb_agg(jsonb_build_object(
        'profile_id',u.id,'username',u.username,'post_id',t.id,'shortcode',t.shortcode,
        'post_url',t.canonical_url,
        'published_at',t.published_at_utc,'slide',a.slide_index,'asset_id',a.id,
        'downloaded_at',a.downloaded_at,'original_detection',a.detection_result,
        'confidence',a.detection_confidence,'detector',a.detector_name,
        'detector_version',a.detector_version,
        'job_ids',ARRAY(SELECT rr.job_id FROM library.receipts rr
                    WHERE rr.asset_id=a.id AND rr.kind='asset'
                      AND (rr.byte_size,rr.sha256,rr.sha512,rr.blake3)=(o.byte_size,o.sha256,o.sha512,o.blake3)
                    ORDER BY rr.job_id))
        ORDER BY t.id,a.slide_index),'[]'::jsonb) AS sources
    -- Its own posts, and those of the photos it was edited from while they show this one.
    FROM (SELECT p.id UNION ALL
        SELECT s.file_id FROM (
            WITH RECURSIVE origins(id) AS (
                SELECT related_file_id FROM library.photo_links WHERE file_id=p.id AND reason='edited'
                UNION ALL
                SELECT k.related_file_id FROM origins JOIN library.photo_links k ON k.file_id=origins.id AND k.reason='edited')
            SELECT id FROM origins) origin
        JOIN library.photo_presence s ON s.file_id=origin.id AND s.shown_file_id=p.id) shows(id)
    JOIN library.photos o ON o.id=shows.id JOIN library.post_photos a ON a.file_id=o.id
    JOIN library.posts t ON t.id=a.post_id JOIN library.profiles u ON u.id=t.profile_id
) src
LEFT JOIN library.captions c ON c.file_id=p.id AND c.id=p.current_caption_id
LEFT JOIN library.photo_hashes h ON h.file_id=p.id;
REVOKE EXECUTE ON FUNCTION library.moving_place(text,text,jsonb),library.moving_name(text,text,jsonb,text),library.moving_at(text,text,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION library.moving_place(text,text,jsonb),library.moving_name(text,text,jsonb,text),library.moving_at(text,text,text) TO muselens_runtime;
-- An index on an expression has no statistics until its table is read.
ANALYZE library.processing_tasks;
UPDATE library.settings SET document=jsonb_build_object('sha256','66ccfbf1ce11760a4c30c9cb33deb0f3af0bef056ff1249a77a96095c0a29c70'::text) WHERE id=-3;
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
SELECT 1/(:'after_encode'='66ccfbf1ce11760a4c30c9cb33deb0f3af0bef056ff1249a77a96095c0a29c70')::int AS reached \gset
COMMIT;
