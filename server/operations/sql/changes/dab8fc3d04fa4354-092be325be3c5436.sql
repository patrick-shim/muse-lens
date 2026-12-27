-- Back to the former names of the hidden folders of the archive.
-- Run by the updater or by the renaming of the server, as muselens_migration and with
-- everything stopped. One transaction: any mismatch changes nothing.
\set ON_ERROR_STOP on
BEGIN;
SET LOCAL search_path=pg_catalog;
SET LOCAL client_min_messages=warning;
SET LOCAL statement_timeout='15min';
SET LOCAL lock_timeout='5s';
SELECT 1/((current_database()='muselens_db' OR (current_database()='muselens_db_dev' AND inet_server_addr() IS NULL))
 AND current_user='muselens_migration' AND session_user=current_user
 AND pg_try_advisory_xact_lock(1144711903::bigint)
 -- A move that began would look for the file under the former name.
 AND NOT EXISTS(SELECT FROM library.processing_tasks WHERE kind='move' AND state IN ('waiting','processing')))::int AS admitted \gset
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
SELECT 1/(:'before_encode'='dab8fc3d04fa43543d706ff35fec42092712c88fde77275b93ef608524df1b1e')::int AS known \gset
CREATE OR REPLACE FUNCTION library.request_move(place bigint, why text, wanted_folder text, wanted_name text, who text, last boolean)
RETURNS uuid LANGUAGE plpgsql SET search_path=pg_catalog AS $$
DECLARE l library.photo_locations%ROWTYPE; job library.processing_tasks%ROWTYPE; made uuid;
BEGIN
 IF why IS NULL OR why NOT IN ('standard_name','trash','restore') OR current_setting('transaction_isolation')<>'read committed'
 THEN RAISE EXCEPTION 'Invalid move'; END IF;
 -- The order of locks is folder, photo, place, as in a publication. The photo is locked
 -- so that two windows cannot count each other's copy.
 IF why<>'trash' THEN
  PERFORM library.lock_folder(storage_location_key,wanted_folder) FROM library.photo_locations WHERE id=place;
 END IF;
 PERFORM FROM library.photos p WHERE p.id=(SELECT file_id FROM library.photo_locations WHERE id=place) FOR NO KEY UPDATE;
 SELECT * INTO STRICT l FROM library.photo_locations WHERE id=place FOR UPDATE;
 SELECT * INTO job FROM library.processing_tasks WHERE kind='move' AND state IN ('waiting','processing')
  AND (details->>'location_id')::bigint=place;
 IF FOUND THEN
  IF job.details->>'reason'=why AND (why='trash'
    OR (job.details->'to'->>'folder',job.details->'to'->>'name')=(coalesce(wanted_folder,''),wanted_name)) THEN
   -- The owner says now that the last one may go too.
   UPDATE library.processing_tasks SET details=details||'{"last":true}'
    WHERE id=job.id AND state='waiting' AND last AND NOT (details->>'last')::boolean;
   RETURN job.id;
  END IF;
  RAISE EXCEPTION 'Another change of this file is open' USING ERRCODE='23505';
 END IF;
 IF NOT ((why='restore' AND l.state='trashed') OR (why='trash' AND l.state IN ('retained','conflicting'))
  OR (why='standard_name' AND l.state='retained')) THEN RAISE EXCEPTION 'The file is not there' USING ERRCODE='55000'; END IF;
 IF why='trash' THEN
  IF NOT last AND NOT library.other_copy(place) THEN RETURN NULL; END IF;
  wanted_folder:='.scrapper-trash'; wanted_name:=place::text;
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
CREATE OR REPLACE FUNCTION library.record_paths(places bigint[], folders text[], filenames text[], conflicting boolean[], who text)
RETURNS void LANGUAGE plpgsql SET search_path=pg_catalog AS $$
BEGIN
 IF (cardinality(folders),cardinality(filenames),cardinality(conflicting)) IS DISTINCT FROM (cardinality(places),cardinality(places),cardinality(places))
  OR (SELECT count(DISTINCT p) FROM unnest(places) p) IS DISTINCT FROM cardinality(places)
 THEN RAISE EXCEPTION 'Invalid paths'; END IF;
 PERFORM FROM library.photos WHERE id IN (SELECT file_id FROM library.photo_locations WHERE id=ANY(places)) ORDER BY id FOR NO KEY UPDATE;
 PERFORM FROM library.photo_locations WHERE id=ANY(places) ORDER BY id FOR UPDATE;
 IF (SELECT count(*) FROM library.photo_locations WHERE id=ANY(places) AND state IN ('retained','conflicting'))<>cardinality(places)
  OR EXISTS(SELECT FROM library.processing_tasks WHERE kind='move' AND state IN ('waiting','processing')
   AND (details->>'location_id')::bigint=ANY(places))
 THEN RAISE EXCEPTION 'A file changed meanwhile' USING ERRCODE='55000'; END IF;
 INSERT INTO library.events(event_type,source_key,occurred_at,actor,file_id,location_id,detail)
 SELECT 'place_moved',gen_random_uuid()::text,clock_timestamp(),who,l.file_id,l.id,jsonb_build_object(
  'from',jsonb_build_object('folder',coalesce(l.relative_directory,''),'name',l.filename),
  'to',jsonb_build_object('folder',coalesce(n.folder,''),'name',n.filename))
 FROM unnest(places,folders,filenames) n(id,folder,filename) JOIN library.photo_locations l ON l.id=n.id
 WHERE (coalesce(l.relative_directory,''),l.filename::text) IS DISTINCT FROM (coalesce(n.folder,''),n.filename);
 -- live_name is checked row by row. Step aside first, under names no photo can have.
 UPDATE library.photo_locations SET filename='.scrapper-moving-'||id WHERE id=ANY(places);
 UPDATE library.photo_locations l SET relative_directory=n.folder,filename=n.filename,absent_at=NULL,asked_at=NULL,
  state=CASE WHEN n.conflicts THEN 'conflicting' ELSE 'retained' END
 FROM unnest(places,folders,filenames,conflicting) n(id,folder,filename,conflicts) WHERE l.id=n.id;
END $$;
-- The folder of the trash on the NAS has the other name, too. The history keeps the paths of its day.
UPDATE library.photo_locations SET relative_directory='.scrapper-trash' WHERE relative_directory='.muselens-trash';
UPDATE library.settings SET document=jsonb_build_object('sha256','092be325be3c5436c2dd16e9d3fe7d7b8e4b8442dff1b6e846b4f4fbfcdbdd10'::text) WHERE id=-3;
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
SELECT 1/(:'after_encode'='092be325be3c5436c2dd16e9d3fe7d7b8e4b8442dff1b6e846b4f4fbfcdbdd10')::int AS reached \gset
COMMIT;
