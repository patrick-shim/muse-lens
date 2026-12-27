-- Synthetic records only; caller owns the transaction and disconnected database.
DO $$
DECLARE key1 text:=jsonb_build_array('reservation-test-1')::text; d jsonb; attempt jsonb; v text; base_id bigint;
BEGIN
 INSERT INTO library.storage_roots(location_key,location_kind,display_name,created_at)
 VALUES('reservation-a','archive','synthetic','now'),('reservation-b','archive','synthetic','now');
 d:=jsonb_build_object('id','reservation-test-1','upload_id','synthetic','storage_location_key','reservation-a',
   'relative_directory','Folder','filename','image.jpg','state','publishing','byte_size',42,
   'sha256',repeat('a',64),'sha512',repeat('b',128),'blake3',repeat('c',64));
 INSERT INTO library.events(event_type,source_key,detail) VALUES('archive_publication',key1,d) RETURNING id INTO base_id;
 -- Different publication, exact same name and bytes is legal.
 INSERT INTO library.events(event_type,source_key,detail) VALUES('archive_publication','["exact-replay"]',d||'{"id":"exact-replay"}');
 -- A different root and a genuinely different folder do not collide.
 INSERT INTO library.events(event_type,source_key,detail) VALUES
 ('archive_publication','["other-root"]',d||'{"storage_location_key":"reservation-b"}'),
 ('archive_publication','["other-folder"]',d||'{"relative_directory":"Other"}');
 FOREACH v IN ARRAY ARRAY['folder','filename','bytes','sha256','sha512','blake3'] LOOP
   attempt:=d||CASE v WHEN 'folder' THEN '{"relative_directory":"folder","filename":"different.jpg"}'::jsonb
     WHEN 'filename' THEN '{"filename":"IMAGE.jpg"}'::jsonb WHEN 'bytes' THEN '{"byte_size":43}'::jsonb
     ELSE jsonb_build_object(v,repeat('d',CASE WHEN v='sha512' THEN 128 ELSE 64 END)) END;
   BEGIN
     INSERT INTO library.events(event_type,source_key,detail) VALUES('archive_publication',jsonb_build_array('reject',v)::text,attempt);
     RAISE EXCEPTION 'Collision admitted: %',v;
   EXCEPTION WHEN unique_violation THEN NULL; END;
 END LOOP;
 -- Settling the same publication is legal; rebinding its own bytes is not.
 PERFORM library.append_fact('archive_publication',key1,'{"state":"committed"}');
 BEGIN
   PERFORM library.append_fact('archive_publication',key1,'{"byte_size":43}');
   RAISE EXCEPTION 'Same-publication identity change admitted';
 EXCEPTION WHEN unique_violation THEN NULL; END;
 -- Preparing facts do not reserve until their revision enters publishing.
 INSERT INTO library.events(event_type,source_key,detail) VALUES('archive_publication','["preparing"]',d||'{"state":"preparing","filename":"IMAGE.jpg"}');
 BEGIN
   PERFORM library.append_fact('archive_publication','["preparing"]','{"state":"publishing"}');
   RAISE EXCEPTION 'Revision collision admitted';
 EXCEPTION WHEN unique_violation THEN NULL; END;
END $$;
DO $$
DECLARE photo bigint; d jsonb;
BEGIN
 INSERT INTO library.photos(byte_size,sha256,sha512,blake3,hash_completeness,created_at,first_observed_at)
 VALUES(43,repeat('e',64),repeat('f',128),repeat('1',64),'complete_triple_hash','now','now') RETURNING id INTO photo;
 INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,created_at,last_seen_at)
 VALUES(photo,'reservation-a','Retained','kept.jpg','retained','now','now');
 d:=jsonb_build_object('id','retained-replay','upload_id','synthetic','storage_location_key','reservation-a',
 'relative_directory','Retained','filename','kept.jpg','state','committed','byte_size',43,
 'sha256',repeat('e',64),'sha512',repeat('f',128),'blake3',repeat('1',64));
 INSERT INTO library.events(event_type,source_key,detail) VALUES('archive_publication','["retained-replay"]',d);
 BEGIN
   INSERT INTO library.events(event_type,source_key,detail) VALUES('archive_publication','["retained-case"]',d||'{"relative_directory":"retained","filename":"other.jpg"}');
   RAISE EXCEPTION 'Retained folder spelling collision admitted';
 EXCEPTION WHEN unique_violation THEN NULL; END;
 BEGIN
   INSERT INTO library.events(event_type,source_key,detail) VALUES('archive_publication','["retained-bytes"]',d||'{"byte_size":44}');
   RAISE EXCEPTION 'Retained byte collision admitted';
 EXCEPTION WHEN unique_violation THEN NULL; END;
 -- SQL NULL and empty directory are the same portable folder, not exact spelling.
 INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,created_at,last_seen_at)
 VALUES(photo,'reservation-a',NULL,'root.jpg','retained','now','now');
 BEGIN
   INSERT INTO library.events(event_type,source_key,detail) VALUES('archive_publication','["null-directory"]',d||'{"relative_directory":"","filename":"different.jpg"}');
   RAISE EXCEPTION 'Null directory spelling collision admitted';
 EXCEPTION WHEN unique_violation THEN NULL; END;
END $$;
-- The worker can choose a name during preparation, then reserve that exact name.
DO $$
DECLARE k text:='["filename-selection"]'; d jsonb;
BEGIN
 d:=jsonb_build_object('id','filename-selection','upload_id','synthetic','storage_location_key','reservation-a',
 'relative_directory','Selection','filename','draft.jpg','state','preparing','byte_size',42,
 'sha256',repeat('a',64),'sha512',repeat('b',128),'blake3',repeat('c',64));
 INSERT INTO library.events(event_type,source_key,detail) VALUES('archive_publication',k,d);
 PERFORM library.append_fact('archive_publication',k,'{"filename":"selected.jpg"}');
 PERFORM library.append_fact('archive_publication',k,'{"state":"publishing"}');
 PERFORM library.append_fact('archive_publication',k,'{"filename":"selected.jpg"}');
 IF library.fact_detail('archive_publication',k)->>'filename'<>'selected.jpg'
 THEN RAISE EXCEPTION 'Selected publication filename was lost'; END IF;
 BEGIN
   PERFORM library.append_fact('archive_publication',k,'{"filename":"late.jpg"}');
   RAISE EXCEPTION 'Reserved filename changed';
 EXCEPTION WHEN unique_violation THEN NULL; END;
 -- An error/retry state must never reopen a previously reserved filename.
 PERFORM library.append_fact('archive_publication',k,'{"state":"error"}');
 BEGIN
   PERFORM library.append_fact('archive_publication',k,'{"state":"preparing","filename":"late.jpg"}');
   RAISE EXCEPTION 'Retry reopened reserved filename';
 EXCEPTION WHEN unique_violation THEN NULL; END;
 PERFORM library.append_fact('archive_publication',k,'{"state":"committed"}');
END $$;
