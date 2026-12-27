-- Invented photos for tests/compact-rules.sh and helpers that run as the caller.
SET LOCAL search_path=pg_catalog,library;
CREATE SCHEMA checks;
GRANT USAGE ON SCHEMA checks TO instagram_runtime;
CREATE SEQUENCE checks.bytes START 1000;
GRANT USAGE ON SEQUENCE checks.bytes TO instagram_runtime;
INSERT INTO storage_roots(location_key,location_kind,display_name,created_at,archive_uuid,enabled,verification_status)
VALUES('nas','smb','NAS','x',gen_random_uuid(),true,'healthy'),('off','smb','Off','x',gen_random_uuid(),false,'healthy'),
 ('early','smb','Early records','x',NULL,false,'unverified');
INSERT INTO clients(id,kind,name,os_name,protocol_version,enabled,created_at)
VALUES('00000000-0000-0000-0000-000000000001','desktop','mac','macos',1,true,now());
INSERT INTO profiles(id,username,created_at,updated_at) VALUES(1,'one','x','x');
CREATE FUNCTION checks.ok(result boolean, what text) RETURNS void LANGUAGE plpgsql AS $$
BEGIN IF result IS NOT TRUE THEN RAISE EXCEPTION 'Failed: %',what; END IF; END $$;
-- Whether a statement is refused with this SQLSTATE.
CREATE FUNCTION checks.refused(statement text, code text) RETURNS boolean LANGUAGE plpgsql AS $$
BEGIN
 BEGIN EXECUTE statement; RAISE EXCEPTION 'done' USING ERRCODE='ZZ001';
 EXCEPTION WHEN OTHERS THEN
  IF SQLSTATE='ZZ001' THEN RETURN false; ELSIF SQLSTATE=code THEN RETURN true; ELSE RAISE; END IF;
 END;
END $$;
CREATE FUNCTION checks.photo(via text DEFAULT 'owner') RETURNS bigint LANGUAGE sql AS $$
 WITH n AS (SELECT nextval('checks.bytes') AS n)
 INSERT INTO library.photos(byte_size,sha256,sha512,blake3,hash_completeness,created_at,first_observed_at,added_at,added_via)
 SELECT n,encode(sha256(n::text::bytea),'hex'),encode(sha512(n::text::bytea),'hex'),encode(sha256(('b'||n)::bytea),'hex'),
  'complete_triple_hash','2026-01-01T00:00:00+00:00','2026-01-01T00:00:00+00:00',clock_timestamp(),via FROM n RETURNING id
$$;
CREATE FUNCTION checks.place(photo bigint, folder text, name text) RETURNS bigint LANGUAGE sql AS $$
 INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,observed_byte_size,created_at,verified_at,last_seen_at)
 SELECT id,'nas',folder,name,'retained',byte_size,'2026-01-01T00:00:00+00:00','x','2026-01-02T00:00:00+00:00' FROM library.photos WHERE id=photo RETURNING id
$$;
CREATE FUNCTION checks.post(photo bigint, place bigint) RETURNS bigint LANGUAGE sql AS $$
 WITH t AS (INSERT INTO library.posts(profile_id,shortcode,canonical_url,discovery_order,source,status,carousel_complete,force_rescan,attempts,discovered_at,last_seen_at,updated_at)
  VALUES(1,'P'||photo,'https://www.instagram.com/p/P'||photo||'/',1,'grid','complete',true,false,1,'x','x','x') RETURNING id)
 INSERT INTO library.post_photos(post_id,slide_index,stable_key,kind,status,force_reprocess,file_id,location_id,attempts,discovered_at,updated_at)
 SELECT id,1,'s','photo','saved',false,photo,place,1,'x','x' FROM t RETURNING id
$$;

-- Every sequence of steps of the two copies of one posted photo. holds: what lies at each
-- path, NULL for nothing. held: what lay there last. made: the edits in their order.
CREATE FUNCTION checks.walk(original bigint, holds bigint[], held bigint[], made bigint[], steps integer) RETURNS bigint LANGUAGE plpgsql AS $$
DECLARE copy integer; act text; next bigint; expected bigint; seen bigint; p record; total bigint:=1;
BEGIN
 expected:=CASE WHEN original=ANY(holds) THEN original
  ELSE (SELECT e FROM unnest(made) WITH ORDINALITY AS m(e,n) WHERE e=ANY(holds) ORDER BY n DESC LIMIT 1) END;
 SELECT * INTO p FROM library.photo_presence WHERE file_id=original;
 IF p.shown_file_id IS DISTINCT FROM expected OR p.present<>coalesce(original=ANY(holds),false) OR p.removed<>(expected IS NULL)
 THEN RAISE EXCEPTION 'Shows %, not %, with % after edits %',p.shown_file_id,expected,holds,made; END IF;
 -- The library lists the post once, at the photo that it shows.
 SELECT CASE WHEN count(*)>1 THEN -1 ELSE max(file_id) END INTO seen FROM library.photo_library
  WHERE file_id=ANY(made||original) AND jsonb_array_length(sources)>0;
 IF seen IS DISTINCT FROM expected THEN RAISE EXCEPTION 'The library shows the post at %, not %',seen,expected; END IF;
 IF steps=0 THEN RETURN total; END IF;
 FOR copy IN 1..2 LOOP
  FOREACH act IN ARRAY ARRAY['edit','delete','return','original'] LOOP
   CONTINUE WHEN CASE act WHEN 'return' THEN holds[copy] IS NOT NULL
     WHEN 'original' THEN holds[copy]=original OR (holds[copy] IS NULL AND held[copy]=original) ELSE holds[copy] IS NULL END;
   BEGIN
    next:=CASE act WHEN 'edit' THEN checks.photo() WHEN 'return' THEN held[copy] WHEN 'original' THEN original END;
    IF holds[copy] IS NOT NULL THEN
     UPDATE library.photo_locations SET state='missing' WHERE filename='copy'||copy||'.jpg' AND state='retained' AND file_id=holds[copy];
    END IF;
    IF next IS NOT NULL THEN PERFORM checks.place(next,'walk','copy'||copy||'.jpg'); END IF;
    IF act='edit' AND NOT library.link_edited_photo(next,holds[copy]) THEN RAISE EXCEPTION 'The edit was not linked'; END IF;
    total:=total+checks.walk(original,
     CASE copy WHEN 1 THEN ARRAY[next,holds[2]] ELSE ARRAY[holds[1],next] END,
     CASE copy WHEN 1 THEN ARRAY[coalesce(next,held[1]),held[2]] ELSE ARRAY[held[1],coalesce(next,held[2])] END,
     CASE act WHEN 'edit' THEN made||next ELSE made END,steps-1);
    RAISE EXCEPTION 'undo' USING ERRCODE='ZZ002';
   EXCEPTION WHEN SQLSTATE 'ZZ002' THEN NULL; END;
  END LOOP;
 END LOOP;
 RETURN total;
END $$;
