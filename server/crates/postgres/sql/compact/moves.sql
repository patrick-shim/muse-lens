-- One archive writer. An intent is a task of kind move: waiting, processing, done or
-- stopped. active_writer allows one publication or move at a time in the whole archive.
CREATE FUNCTION library.portable_path(folder text, filename text) RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE
 RETURN library.portable_key(coalesce(nullif(folder,'')||'/','')||filename);
-- The place that an open intent moves, and its two names with their root. NULL for every other
-- task. Asked through these, one is found by its index however many wait: the statistics of a
-- large table know nothing of thousands that were asked for a minute ago.
CREATE FUNCTION library.moving_place(kind text, state text, details jsonb) RETURNS bigint LANGUAGE sql IMMUTABLE PARALLEL SAFE
 RETURN CASE WHEN kind='move' AND state IN ('waiting','processing') THEN (details->>'location_id')::bigint END;
CREATE FUNCTION library.moving_name(kind text, state text, details jsonb, way text) RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE
 RETURN CASE WHEN kind='move' AND state IN ('waiting','processing') THEN
  (details->>'storage_location_key')||chr(10)||library.portable_path(details->way->>'folder',details->way->>'name') END;
-- A file has one open intent.
CREATE UNIQUE INDEX moving_place ON library.processing_tasks(library.moving_place(kind,state,details))
 WHERE library.moving_place(kind,state,details) IS NOT NULL;
CREATE INDEX moving_from ON library.processing_tasks(library.moving_name(kind,state,details,'from') COLLATE "C")
 WHERE library.moving_name(kind,state,details,'from') IS NOT NULL;
CREATE INDEX moving_to ON library.processing_tasks(library.moving_name(kind,state,details,'to') COLLATE "C")
 WHERE library.moving_name(kind,state,details,'to') IS NOT NULL;
-- The places with an open intent from or to a name.
CREATE FUNCTION library.moving_at(root text, folder text, filename text) RETURNS SETOF bigint
LANGUAGE sql STABLE SET search_path=pg_catalog AS $$
 SELECT library.moving_place(kind,state,details) FROM library.processing_tasks
  WHERE library.moving_name(kind,state,details,'from') COLLATE "C"=root||chr(10)||library.portable_path(folder,filename)
 UNION ALL SELECT library.moving_place(kind,state,details) FROM library.processing_tasks
  WHERE library.moving_name(kind,state,details,'to') COLLATE "C"=root||chr(10)||library.portable_path(folder,filename)
$$;
-- The key of the publication that a row of its history belongs to.
CREATE FUNCTION library.publication_of(e library.events) RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE
 RETURN CASE WHEN e.event_type='archive_publication' THEN e.source_key ELSE e.source_key::jsonb->>0 END;
-- What is being published at a name now. Folder, name and bytes cannot change from then on, so
-- the row that says so is found by them. Those published before have a later row.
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
-- A name is taken by a file that is there now or by an open intent, not by the past.
-- The caller holds the lock of the folder, see lock_folder.
CREATE FUNCTION library.name_taken(root text, wanted_folder text, wanted_name text, place bigint) RETURNS boolean
LANGUAGE sql STABLE SET search_path=pg_catalog AS $$
 SELECT EXISTS(SELECT FROM library.photo_locations WHERE storage_location_key=root AND id IS DISTINCT FROM place
   AND state='retained' AND library.portable_key(relative_path) COLLATE "C"=library.portable_path(wanted_folder,wanted_name) COLLATE "C")
  OR EXISTS(SELECT FROM library.photo_locations WHERE storage_location_key=root AND id IS DISTINCT FROM place
   AND state='conflicting' AND library.portable_key(relative_path) COLLATE "C"=library.portable_path(wanted_folder,wanted_name) COLLATE "C")
  OR EXISTS(SELECT FROM library.moving_at(root,wanted_folder,wanted_name) other WHERE other IS DISTINCT FROM place)
  OR EXISTS(SELECT FROM library.publishing_at(root,wanted_folder,wanted_name))
$$;
CREATE FUNCTION library.lock_folder(root text, folder text) RETURNS void LANGUAGE sql SET search_path=pg_catalog AS $$
 SELECT pg_advisory_xact_lock(hashtextextended(jsonb_build_array(root,library.portable_key(coalesce(folder,'')))::text,1))
$$;
-- Ask for a rename (standard_name), the trash, a restore or, from the trash only, to delete the
-- file for good. A repeated request returns the same intent. NULL: this is the last copy and the owner was not told so (last).
CREATE FUNCTION library.request_move(place bigint, why text, wanted_folder text, wanted_name text, who text, last boolean)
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
-- Whether the photo has another file on the NAS that nobody is sending to the trash. A root
-- that is off, a second record of the same path and bytes that failed a check are none.
CREATE FUNCTION library.other_copy(place bigint) RETURNS boolean LANGUAGE sql STABLE SET search_path=pg_catalog AS $$
 SELECT EXISTS(SELECT FROM library.photo_locations l JOIN library.photo_locations o ON o.file_id=l.file_id AND o.id<>l.id
  JOIN library.storage_roots r ON r.location_key=o.storage_location_key AND r.archive_uuid IS NOT NULL AND r.enabled
  WHERE l.id=place AND o.state IN ('retained','conflicting') AND o.absent_at IS NULL AND o.verified_at IS NOT NULL
   AND (o.storage_location_key<>l.storage_location_key
    OR library.portable_key(o.relative_path) COLLATE "C"<>library.portable_key(l.relative_path) COLLATE "C")
   AND NOT EXISTS(SELECT FROM library.processing_tasks t WHERE library.moving_place(t.kind,t.state,t.details)=o.id
    AND t.details->>'reason'='trash'))
$$;
-- The next intent to carry out, or none. One whose lease ended comes first and is
-- continued from its step. A new fence ends every earlier claim.
CREATE FUNCTION library.claim_move(worker uuid, seconds integer) RETURNS SETOF library.processing_tasks LANGUAGE plpgsql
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
-- Record a step before its file operation and keep the lease. False: another claim owns it.
CREATE FUNCTION library.move_step(job uuid, fence bigint, step text, seconds integer) RETURNS boolean LANGUAGE sql
SET search_path=pg_catalog AS $$
 WITH done AS (UPDATE library.processing_tasks SET details=details||jsonb_build_object('step',step),
   last_heartbeat_at=clock_timestamp(),lease_expires_at=clock_timestamp()+make_interval(secs=>seconds)
  WHERE id=job AND kind='move' AND state='processing' AND fence_generation=fence RETURNING 1)
 SELECT EXISTS(SELECT FROM done)
$$;
-- Close an intent. problem NULL: done. last_folder and last_name say where the file is now, for
-- example beside its old name, or are NULL when it is not where this program put it.
CREATE FUNCTION library.close_move(job uuid, fence bigint, problem text, last_folder text, last_name text)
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
-- Files that the owner renamed or exchanged. All paths change together, so two places can
-- take each other's name. conflicting: another file holds the same portable name. The same
-- path again changes only that. Refuses places that are gone or have an open intent.
CREATE FUNCTION library.record_paths(places bigint[], folders text[], filenames text[], conflicting boolean[], who text)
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
REVOKE EXECUTE ON FUNCTION library.portable_path(text,text),library.moving_place(text,text,jsonb),library.moving_name(text,text,jsonb,text),library.moving_at(text,text,text),library.publication_of(library.events),library.publishing_at(text,text,text),library.name_taken(text,text,text,bigint),library.lock_folder(text,text),
 library.request_move(bigint,text,text,text,text,boolean),library.other_copy(bigint),library.claim_move(uuid,integer),
 library.move_step(uuid,bigint,text,integer),library.close_move(uuid,bigint,text,text,text),
 library.record_paths(bigint[],text[],text[],boolean[],text) FROM PUBLIC;
