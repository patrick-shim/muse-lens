-- Invented rows in the proportions of a grown library, so that PostgreSQL plans as it would
-- there. Disconnected fixture only.
SET session_replication_role=replica; SET search_path=library,pg_catalog;
INSERT INTO profiles(id,username,created_at,updated_at,settings_updated_at,enabled,display_order)
 SELECT n,'user'||n,'2026','2026',now(),true,n FROM generate_series(1,60) n;
INSERT INTO settings(id,category,name,revision_no,document,created_by,created_at) VALUES(1,'policy','download',1,'{}','f',now());
INSERT INTO storage_roots(location_key,location_kind,display_name,created_at,archive_uuid,enabled,verification_status)
 VALUES('root','archive','t','2026',gen_random_uuid(),true,'healthy');
INSERT INTO clients(id,kind,name,os_name,protocol_version,created_at,enabled)
 SELECT md5(n::text)::uuid,CASE WHEN n=3 THEN 'worker' ELSE 'desktop' END,'c'||n,'t',1,now(),true FROM generate_series(1,3) n;
INSERT INTO posts(id,profile_id,shortcode,canonical_url,discovery_order,source,status,carousel_complete,force_rescan,attempts,discovered_at,last_seen_at,updated_at)
 SELECT n,1+n%60,'P'||n,'https://x/p/P'||n||'/',n,'grid','complete',true,false,1,'2026','2026','2026' FROM generate_series(1,6000) n;
INSERT INTO photos(id,byte_size,sha256,sha512,blake3,hash_completeness,created_at,first_observed_at,added_at,added_via)
 SELECT n,400000+n%999,encode(sha256(n::text::bytea),'hex'),encode(sha512(n::text::bytea),'hex'),encode(sha256(('b'||n)::bytea),'hex'),'complete_triple_hash','2026','2026',
  CASE WHEN n>15000 THEN now()-((30000-n)||' minutes')::interval END,CASE WHEN n>15000 THEN 'collected' END FROM generate_series(1,30000) n;
INSERT INTO photo_locations(id,file_id,storage_location_key,relative_directory,filename,state,created_at,last_seen_at)
 SELECT n,n,'root','user'||(1+n%60),'2026-01-01_user_P'||n||'_01.jpg','retained','2026','2026' FROM generate_series(1,30000) n;
INSERT INTO post_photos(id,post_id,slide_index,stable_key,kind,status,force_reprocess,file_id,location_id,attempts,discovered_at,updated_at)
 SELECT n,1+n/4,1+n%4,'k'||n,'photo','saved',false,CASE WHEN n<=15000 THEN n+15000 END,CASE WHEN n<=15000 THEN n+15000 END,1,'2026','2026' FROM generate_series(1,22000) n;
INSERT INTO captions(id,file_id,origin,caption,details,provider,model,prompt_revision,created_at)
 SELECT n,n,'model',repeat('사진 설명 문장입니다 ',12),'{}','ollama','m','r',now()-((30000-n)||' minutes')::interval FROM generate_series(1,30000) n;
UPDATE photos SET current_caption_id=id;
INSERT INTO campaigns(id,agent_id,config_revision_id,storage_location_key,state,profile_count,created_at)
 SELECT md5('g'||n)::uuid,md5('1')::uuid,1,'root','finished',60,now() FROM generate_series(1,50) n;
INSERT INTO jobs(id,campaign_id,campaign_position,profile_id,job_type,config_revision_id,storage_location_key,profile_snapshot,config_overrides_snapshot,execution_contract,state,priority,not_before,requested_by,cancel_requested,created_at,finished_at,scan_id)
 SELECT md5('j'||n)::uuid,md5('g'||(1+n/60))::uuid,n%60,1+n%60,'sync',1,'root','{}','{}','f',CASE WHEN n>2980 THEN 'queued' ELSE 'succeeded' END,1,now(),'f',false,now(),now()-interval '1 day',n FROM generate_series(1,2999) n;
UPDATE jobs SET state='running' WHERE id=md5('j2999')::uuid;
INSERT INTO job_runs(id,job_id,attempt_number,agent_id,browser_name,resolved_config,resolved_config_sha256,storage_snapshot,state,fence_generation,lease_token_sha256,lease_expires_at,progress,started_at,last_heartbeat_at,browser_slot)
 SELECT id,id,1,md5('1')::uuid,'f',jsonb_build_object('x',repeat('y',900)),repeat('a',64),'{}',CASE WHEN state='running' THEN 'running' ELSE 'succeeded' END,1,
  decode(repeat('11',32),'hex'),now()+interval '1 day','{}',now(),now(),1 FROM jobs WHERE state<>'queued';
INSERT INTO job_posts(job_id,post_id,scan_id,discovery_position,discovery_disposition,frontier_member,job_state,carousel_complete,created_at,updated_at,membership_state)
 SELECT md5('j'||n)::uuid,60*k+1+n%60-1,n,k,'new',true,CASE WHEN n>2980 THEN 'actionable' ELSE 'complete' END,true,now(),now(),'member'
 FROM generate_series(1,2999) n,generate_series(1,20) k;
INSERT INTO receipts(id,kind,agent_id,created_at,job_id,asset_id,created_run_id,last_run_id,descriptor,descriptor_sha256,byte_size,sha256,sha512,blake3,state,report_id,verified_file_version_id,verification_origin,terminal_at,updated_at)
 SELECT md5('r'||n)::uuid,'asset',md5('1')::uuid,now(),j,n,j,j,'{}',repeat('a',64),5,encode(sha256(n::text::bytea),'hex'),repeat('b',128),repeat('c',64),
  CASE WHEN n>15000 THEN 'filtered' ELSE 'retained' END,md5('q'||n)::uuid,n,'staged_file',now()-((22000-n)||' minutes')::interval,now()
 FROM (SELECT n,md5('j'||(CASE WHEN n>21900 THEN 2999 ELSE 1+n%2900 END))::uuid j FROM generate_series(1,22000) n) s;
INSERT INTO receipts(kind,agent_id,created_at,request_id,request_sha256,response_status,response_body,expires_at)
 SELECT 'replay',md5('1')::uuid,now(),gen_random_uuid(),decode(repeat('11',32),'hex'),200,jsonb_build_object('operation','x','d',repeat('z',500)),
  now()+((n-2500)||' minutes')::interval FROM generate_series(1,45000) n;
INSERT INTO processing_tasks(kind,state,receipt_id,priority,not_before,finished_at,attempt_number,fence_generation)
 SELECT 'verify','succeeded',md5('r'||n)::uuid,1,now(),now(),1,1 FROM generate_series(1,22000) n;
INSERT INTO processing_tasks(kind,state,upload_id,receipt_id,priority,not_before,finished_at,attempt_number,fence_generation)
 SELECT 'publish','succeeded',gen_random_uuid(),md5('r'||n)::uuid,1,now(),now(),1,1 FROM generate_series(1,15000) n;
INSERT INTO processing_tasks(kind,state,file_id,caption_id,attempt,client_id,lease_expires_at,provider,model,prompt_revision)
 SELECT 'caption','saved',n,n,gen_random_uuid(),md5('1')::uuid,now(),'ollama','m','r' FROM generate_series(15001,30000) n;
INSERT INTO processing_tasks(kind,state,attempt_id,asset_id,attempt_number,details) SELECT 'attempt','saved',n,n,1,'{"sha256":"x"}' FROM generate_series(1,22000) n;
INSERT INTO processing_tasks(kind,state,publication_id,attempt_id,asset_id,details) SELECT 'publication','committed',n,n,n,'{"sha256":"x"}' FROM generate_series(1,15000) n;
INSERT INTO events(event_type,source_key,detail,file_id,asset_id,receipt_id,occurred_at)
 SELECT 'detection','["'||n||'"]',jsonb_build_object('a',repeat('v',400)),CASE WHEN n<=30000 THEN n END,1+n%22000,md5('r'||(1+n%22000))::uuid,now() FROM generate_series(1,75000) n;
INSERT INTO events(event_type,source_key,job_id,asset_id,occurred_at,detail)
 SELECT 'attached_upload',jsonb_build_array(job_id,asset_id)::text,job_id,asset_id,now(),jsonb_build_object('upload_id',gen_random_uuid()) FROM receipts WHERE kind='asset';
-- What the app stored: a publication for each photo, and a revision of it for each step.
INSERT INTO events(event_type,source_key,task_id,occurred_at,detail)
 SELECT CASE WHEN step=0 THEN 'archive_publication' ELSE 'archive_publication_revision' END,
  (CASE WHEN step=0 THEN jsonb_build_array(t.id) ELSE jsonb_build_array(jsonb_build_array(t.id)::text,step) END)::text,t.id,now(),
  jsonb_build_object('id',t.id,'upload_id',t.upload_id,'storage_location_key','root','relative_directory','user'||(1+t.n%60),'filename','2026-01-01_user_P'||t.n||'_01.jpg',
   'state',(ARRAY['preparing','publishing','committed'])[1+step],'byte_size',5,'sha256',repeat('a',64),'sha512',repeat('b',128),'blake3',repeat('c',64))
 FROM (SELECT id,upload_id,row_number() OVER () AS n FROM processing_tasks WHERE kind='publish') t,generate_series(0,2) step;
RESET session_replication_role;
VACUUM ANALYZE;
