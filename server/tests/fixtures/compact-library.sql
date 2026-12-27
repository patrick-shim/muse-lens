SET LOCAL search_path=library,pg_catalog;
INSERT INTO profiles(id,username,created_at,updated_at) SELECT n,'user'||n,'2026','2026' FROM generate_series(1,4)n;
INSERT INTO posts(id,profile_id,shortcode,canonical_url,discovery_order,source,status,
 carousel_complete,force_rescan,attempts,discovered_at,last_seen_at,updated_at)
SELECT n,n,'P'||n,'https://www.instagram.com/p/P'||n||'/',1,'grid','complete',true,false,1,'2026','2026','2026'
FROM generate_series(1,2)n;
INSERT INTO photos(id,byte_size,sha256,sha512,blake3,hash_completeness,created_at,first_observed_at)
SELECT n,42,repeat(n::text,64),repeat(n::text,128),repeat(n::text,64),'complete_triple_hash','2026','2026'
FROM generate_series(1,3)n;
INSERT INTO storage_roots(location_key,location_kind,display_name,created_at,archive_uuid,enabled,
 verification_status,mac_root,windows_root,linux_root)
VALUES('root','archive','test','2026',gen_random_uuid(),true,'healthy','/Volumes/Test','D:\test','/mnt/test');
INSERT INTO photo_locations(id,file_id,storage_location_key,relative_directory,filename,state,observed_byte_size,created_at,last_seen_at,deleted_at)
VALUES(1,1,'root','사진','東京中文.jpg','retained',42,'2026','2026',NULL),
      (2,1,'root','elsewhere','alias.jpg','retained',42,'2026','2026',NULL),
      (3,2,'root','absent','not-here.jpg','missing',42,'2026','2026',NULL),
      (4,3,'root','filtered',NULL,'filtered',42,'2026','2026','2026');
INSERT INTO post_photos(id,post_id,slide_index,stable_key,kind,status,force_reprocess,file_id,location_id,attempts,discovered_at,updated_at)
VALUES(1,1,1,'a','photo','saved',false,1,1,1,'2026','2026'),
      (2,2,1,'b','photo','saved',false,1,2,1,'2026','2026'),
      (3,2,2,'c','photo','error',false,NULL,NULL,1,'2026','2026');
INSERT INTO captions(id,file_id,origin,caption,details,snapshot_sha256,source_path,created_at)
VALUES(1,1,'import','First caption','{}',repeat('c',64),'source','2026-01-01');
INSERT INTO captions(id,file_id,origin,caption,details,supersedes_id,created_at)
VALUES(2,1,'human','Second caption','{}',1,'2026-01-02');
UPDATE photos SET current_caption_id=2 WHERE id=1;
INSERT INTO settings(id,category,name,revision_no,document,created_by,created_at)
VALUES(1,'policy','default',1,'{}','fixture',now());
INSERT INTO clients(id,kind,name,os_name,protocol_version,created_at)
SELECT md5(n::text)::uuid,'desktop','client'||n,'test',1,now() FROM generate_series(1,4)n;
INSERT INTO jobs(id,profile_id,job_type,config_revision_id,storage_location_key,profile_snapshot,
 config_overrides_snapshot,execution_contract,state,priority,not_before,requested_by,cancel_requested,created_at)
SELECT md5(n::text)::uuid,n,'sync',1,'root','{}','{}','fixture','running',1,now(),'fixture',false,now()
FROM generate_series(1,4)n;
INSERT INTO job_runs(id,job_id,attempt_number,agent_id,browser_name,resolved_config,resolved_config_sha256,
 storage_snapshot,state,fence_generation,lease_token_sha256,lease_expires_at,progress,started_at,last_heartbeat_at,browser_slot)
SELECT id,id,1,id,'fixture','{}',repeat('a',64),'{}','running',1,decode(repeat('11',32),'hex'),now()+interval '1 minute',
 '{}',now(),now(),profile_id FROM jobs WHERE profile_id<=3;
DO $$
BEGIN
 IF (SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
      WHERE c.relkind IN ('r','p','f') AND n.nspname NOT LIKE 'pg_%' AND n.nspname<>'information_schema')<>18
 OR NOT EXISTS(SELECT FROM photo_library WHERE file_id=1 AND jsonb_array_length(sources)=2
   AND jsonb_array_length(locations)=2 AND mac_path='/Volumes/Test/사진/東京中文.jpg'
   AND windows_path='D:\test\사진\東京中文.jpg' AND linux_path='/mnt/test/사진/東京中文.jpg'
   AND person_result IS NULL AND caption='Second caption')
 THEN RAISE EXCEPTION 'Inventory cardinality or platform path mismatch'; END IF;
 BEGIN
    UPDATE captions SET caption='overwrite' WHERE id=1;
    RAISE EXCEPTION 'Overwrite allowed';
 EXCEPTION WHEN SQLSTATE '55000' THEN NULL; END;
 BEGIN
    UPDATE jobs SET profile_id=1 WHERE profile_id=2;
    RAISE EXCEPTION 'Duplicate active profile';
 EXCEPTION WHEN unique_violation THEN NULL; END;
 BEGIN
    UPDATE job_runs SET browser_slot=4 WHERE browser_slot=1;
    RAISE EXCEPTION 'Fourth slot allowed';
 EXCEPTION WHEN check_violation THEN NULL; END;
 BEGIN
    UPDATE job_runs SET agent_id=md5('1')::uuid WHERE browser_slot=2;
    RAISE EXCEPTION 'Two jobs per client allowed';
 EXCEPTION WHEN unique_violation THEN NULL; END;
 BEGIN
    UPDATE photo_locations SET relative_directory='사진',filename='東京中文.JPG' WHERE id=2;
    RAISE EXCEPTION 'Case collision allowed';
 EXCEPTION WHEN unique_violation THEN NULL; END;
 BEGIN
    UPDATE post_photos SET location_id=3 WHERE id=1;
    RAISE EXCEPTION 'Wrong original accepted';
 EXCEPTION WHEN foreign_key_violation THEN NULL; END;
END $$;
