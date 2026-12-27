SET LOCAL search_path=pg_catalog,library;
SELECT setval('library.settings_id_seq',100),setval('library.captions_id_seq',10);
SET LOCAL ROLE instagram_runtime;
EXECUTE configurations_intern('{"config_version":4}',repeat('a',64),'fixture',NULL);
EXECUTE configurations_activate(101,'fixture');
EXECUTE configurations_intern('{"config_version":4}',repeat('a',64),'fixture',NULL);
EXECUTE configurations_intern('{"config_version":4,"new":true}',repeat('b',64),'fixture',NULL);
EXECUTE configurations_activate(103,'fixture');
EXECUTE agents_desktop(md5('fixture')::uuid,'fixture','mac','test',1,'{}');
EXECUTE agents_credential(gen_random_uuid(),md5('fixture')::uuid,decode(repeat('ab',32),'hex'));
EXECUTE agents_lookup(md5('fixture')::uuid,decode(repeat('ab',32),'hex')) \gset
EXECUTE idempotency_store(md5('fixture')::uuid,md5('test')::uuid,decode(repeat('aa',32),'hex'),200,'{"operation":"test"}');
EXECUTE idempotency_load(md5('fixture')::uuid,md5('test')::uuid) \gset
EXECUTE analysis_receipts_create(md5('asset')::uuid,md5('1')::uuid,1,md5('1')::uuid,md5('1')::uuid,'{}',repeat('b',64),42,repeat('1',64),repeat('1',128),repeat('1',64),'awaiting_analysis');
EXECUTE analysis_receipts_save_report(md5('report')::uuid,md5('asset')::uuid,md5('1')::uuid,md5('1')::uuid,1,'p','m','{}','digest');
EXECUTE analysis_receipts_enqueue(md5('task')::uuid,md5('asset')::uuid);
EXECUTE asset_history_source('user1','P1','a','2026','{}');
EXECUTE asset_history_source('user1','P1','a','2026','{}');
EXECUTE asset_history_link(1,101,'2026');
EXECUTE asset_history_find_link(1,101) \gset
EXECUTE append_file_version('{"asset_id":1,"catalog_media_object_id":1,"catalog_file_instance_id":1,"retention_outcome":"saved"}');
SELECT library.append_fact('file_version','[101]','{"retention_outcome":"missing"}');
SELECT library.append_fact('file_version','[101]','{"retention_outcome":"missing"}');
SAVEPOINT interrupted;
SELECT library.append_fact('file_version','[101]','{"retention_outcome":"deleted"}');
ROLLBACK TO interrupted;
UPDATE photo_locations SET state='retained',verified_at='2026' WHERE file_id=2;
DO $$
DECLARE token uuid; result bigint; owner_id uuid:=md5('fixture')::uuid;
BEGIN
 IF NOT EXISTS(SELECT FROM settings WHERE id=103 AND active AND category='policy')
 OR (SELECT count(*) FROM settings WHERE category='policy' AND name='download')<>2
 OR (SELECT count(*) FROM events WHERE event_type='source')<>1
 OR (SELECT count(*) FROM events WHERE event_type='file_version_revision')<>1
 OR NOT EXISTS(SELECT FROM events WHERE event_type='file_version' AND detail->>'retention_outcome'='saved')
 OR library.fact_detail('file_version','[101]')->>'retention_outcome' IS DISTINCT FROM 'missing'
 OR NOT EXISTS(SELECT FROM receipts WHERE kind='asset' AND analysis->>'report_sha256'='digest')
 OR NOT EXISTS(SELECT FROM processing_tasks WHERE kind='verify' AND state='queued')
 THEN RAISE EXCEPTION 'Runtime identity mismatch'; END IF;
 UPDATE photos SET person_result='no_human' WHERE id=2;
 IF library.claim_caption(2,owner_id,'ollama','fixture','r') IS NOT NULL THEN RAISE EXCEPTION 'Nonhuman admitted'; END IF;
 UPDATE photos SET person_result='human' WHERE id=2;
 token:=library.claim_caption(2,owner_id,'ollama','fixture','r');
 IF token IS NULL OR library.claim_caption(2,owner_id,'ollama','fixture','r') IS NOT NULL
 OR library.complete_caption(2,owner_id,gen_random_uuid(),'Test') IS NOT NULL
 THEN RAISE EXCEPTION 'Bad caption claim'; END IF;
 UPDATE processing_tasks SET lease_expires_at=now()-interval '1 minute' WHERE attempt=token;
 IF library.complete_caption(2,owner_id,token,'Test') IS NOT NULL THEN RAISE EXCEPTION 'Late completion'; END IF;
 token:=library.claim_caption(2,owner_id,'ollama','fixture','r');
 result:=library.complete_caption(2,owner_id,token,'Test');
 IF result IS NULL OR library.complete_caption(2,owner_id,token,'Test') IS DISTINCT FROM result
 OR library.complete_caption(2,owner_id,token,'Other') IS NOT NULL
 OR library.claim_caption(2,owner_id,'ollama','fixture','r') IS NOT NULL
 OR (SELECT count(*) FROM captions WHERE file_id=2)<>1
 THEN RAISE EXCEPTION 'Invalid replay'; END IF;
END $$;
