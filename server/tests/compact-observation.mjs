// Emit reviewed operator reads for the existing disconnected compact-runtime fixture.
import {readFileSync,readdirSync} from 'node:fs';
const dir='operations/sql/observation/compact/';
const files=readdirSync(dir).filter(f=>f.endsWith('.sql')).sort();
if(files.length!==14)throw Error('Observation statement inventory changed');
const queries=Object.fromEntries(files.map(f=>[f.slice(0,-4),readFileSync(dir+f,'utf8').trim().replace(/;$/,'')]));
console.log('SET LOCAL ROLE muselens_backup; SET LOCAL search_path=pg_catalog,library;');
function mutate(sql) {
  console.log('SET LOCAL ROLE muselens_runtime;',sql,'SET LOCAL ROLE muselens_backup;');
}
for(const [name,sql] of Object.entries(queries))console.log(`PREPARE obs_${name} AS ${sql};`);
const job="md5('1')::uuid",campaign="md5('observation-campaign')::uuid",archive="md5('observation-archive')::uuid";
const args={assets:['1','100'],campaign:[campaign,'1'],counts:['1'],job_counts:[job,'ARRAY[1]::bigint[]'],job_scope:[job,'100'],pending_receipts:[campaign,job,'100'],person_uploads:[job],posts:['1','100'],profile:["'user1'"],receipt_paths:[job,archive],reports:[job,'100'],retained:['1','100'],runs:[job,'100'],versions:['1','100']};
function bound(name,values=args[name]){return queries[name].replace(/\$(\d+)/g,(_,n)=>values[Number(n)-1]);}
function assertion(name,condition,values=args[name],label=name){console.log(`DO $$ BEGIN IF (SELECT ${condition} FROM (${bound(name,values)}) got) IS DISTINCT FROM TRUE THEN RAISE EXCEPTION 'Compact observation ${label}'; END IF; END $$;`);}
mutate(`
UPDATE library.storage_roots SET archive_uuid=md5('observation-archive')::uuid WHERE location_key='root';
INSERT INTO library.campaigns(id,agent_id,config_revision_id,storage_location_key,state,profile_count,created_at)
 VALUES(${campaign},${job},103,'root','open',1,clock_timestamp());
UPDATE library.jobs SET campaign_id=${campaign},campaign_position=1,config_revision_id=103 WHERE id=${job};
INSERT INTO library.job_posts(job_id,post_id,scan_id,discovery_position,discovery_disposition,frontier_member,job_state,carousel_complete,expected_assets,created_at,updated_at,membership_state)
 VALUES(${job},1,101,1,'new',true,'accepted',true,1,clock_timestamp(),clock_timestamp(),'verified');
SELECT library.append_fact('file_version','[101]',jsonb_build_object('retention_outcome','saved','filename','東京中文.jpg','byte_size',42,'sha256',repeat('1',64),'sha512',repeat('1',128),'blake3',repeat('1',64),'hash_completeness','complete_triple_hash','deleted_at',NULL));
`);
for(const [name,values] of Object.entries(args))console.log(`EXECUTE obs_${name}(${values.join(',')});`);
assertion('profile',"count(*)=1 AND min(id)=1 AND min(username)='user1' AND min(revision_id)=103");
assertion('posts',"count(*)=1 AND bool_and(jsonb_build_array->>1='P1')");
assertion('assets',"count(*)=1 AND bool_and(jsonb_build_array->>2='1')");
assertion('campaign','count(*)=1 AND bool_and(job_id='+job+')');
assertion('campaign','count(*)=0',[campaign,'2'],'campaign profile isolation');
assertion('pending_receipts','count(*)=1');
assertion('pending_receipts','count(*)=0',["md5('foreign-campaign')::uuid",job,'100'],'receipt campaign isolation');
assertion('retained',"count(*)=1 AND bool_and(binding_valid) AND bool_and(binding_failure='none')");
mutate(`UPDATE library.receipts SET state='retained',verified_file_version_id=101,verification_origin='archive_file',terminal_at=clock_timestamp() WHERE id=md5('asset')::uuid;`);
assertion('job_counts',"bool_and((jsonb_build_object->>'retained_proof_errors')::int=0)");
assertion('receipt_paths','count(*)=2 AND count(location)=2');
mutate(`SELECT library.append_fact('file_version','[101]',jsonb_build_object('sha256',repeat('d',64)));`);
assertion('retained',"count(*)=1 AND bool_and(NOT binding_valid) AND bool_and(binding_failure='sha256')",args.retained,'version hash mismatch');
assertion('job_counts',"bool_and((jsonb_build_object->>'retained_proof_errors')::int=1)",args.job_counts,'receipt proof mismatch');
assertion('receipt_paths','count(*)=1 AND count(location)=0',args.receipt_paths,'unresolved mismatched proof');
mutate(`SELECT library.append_fact('file_version','[101]',jsonb_build_object('sha256',repeat('1',64)));
UPDATE library.photos SET sha512=repeat('d',128) WHERE id=1;`);
assertion('retained',"count(*)=1 AND bool_and(NOT binding_valid) AND bool_and(binding_failure='sha512')",args.retained,'catalog hash mismatch');
assertion('job_counts',"bool_and((jsonb_build_object->>'retained_proof_errors')::int=1)",args.job_counts,'catalog proof mismatch');
mutate(`UPDATE library.photos SET sha512=repeat('1',128) WHERE id=1;
UPDATE library.post_photos SET kind='video' WHERE id=1;`);
assertion('job_counts',"bool_and((jsonb_build_object->>'retained_proof_errors')::int=1)",args.job_counts,'asset kind mismatch');
mutate(`UPDATE library.post_photos SET kind='photo' WHERE id=1;`);
mutate(`UPDATE library.receipts SET state='awaiting_upload',verified_file_version_id=NULL,verification_origin=NULL,terminal_at=NULL WHERE id=md5('asset')::uuid;`);
for(const state of ['ownership_skipped','acquisition_skipped']) {
  mutate(`UPDATE library.job_posts SET job_state='${state}' WHERE job_id=${job};`);
  assertion('pending_receipts','count(*)=0',args.pending_receipts,`${state} receipt exclusion`);
  assertion('job_counts',"bool_and((jsonb_build_object->>'acquisition_omitted_receipts')::int=1 AND (jsonb_build_object->>'receipt_pending')::int=0)",args.job_counts,`${state} receipt counts`);
}
// Policy 3 (configuration version 5) also uploads uncertain photos.
mutate(`INSERT INTO library.processing_tasks(id,kind,state,job_id,run_id,details)
 VALUES(md5('observed-upload')::uuid,'upload','accepted',${job},${job},'{"byte_size":42}');
UPDATE library.receipts SET upload_id=md5('observed-upload')::uuid,report_id=md5('observed-report')::uuid WHERE id=md5('asset')::uuid;`);
for(const [version,decision,error,wrong] of [
  ['4','human',false,0],['4','uncertain',false,1],['4','human',true,1],['4','no_human',false,1],
  ['5','human',false,0],['5','uncertain',false,0],['5','uncertain',true,0],['5','human',true,1],['5','no_human',false,1]]) {
  mutate(`UPDATE library.job_runs SET resolved_config='{"config_version":${version}}' WHERE id=${job};
UPDATE library.receipts SET analysis=jsonb_build_object('run_id',${job},'report',jsonb_build_object('analysis',
 jsonb_build_object('decision','${decision}','had_error',${error}))) WHERE id=md5('asset')::uuid;`);
  assertion('person_uploads',`uploads=1 AND uploaded_bytes=42 AND ineligible_uploads=${wrong}`,args.person_uploads,`version ${version} ${decision} ${error}`);
}
// What the archive caption channel says about the person check of the only photo.
const offer=readFileSync('crates/postgres/sql/compact/caption_offers.sql','utf8').trim().replaceAll('$1','9000000000000').replaceAll('$2',archive).replaceAll('$3',job).replaceAll('$4','false');
function checked(expected,label){console.log(`DO $$ BEGIN IF (SELECT count(*)=1 AND bool_and(person_checked IS NOT DISTINCT FROM ${expected}) FROM (${offer}) got) IS DISTINCT FROM TRUE THEN RAISE EXCEPTION 'Caption offer: ${label}'; END IF; END $$;`);}
function kept(decision){return `UPDATE library.receipts SET state='retained',verified_file_version_id=101,verification_origin='archive_file',terminal_at=clock_timestamp(),
 analysis=jsonb_build_object('run_id',${job},'report',jsonb_build_object('analysis',jsonb_build_object('decision','${decision}','had_error',false))) WHERE id=md5('asset')::uuid;`;}
mutate(`UPDATE library.photos SET current_caption_id=NULL WHERE id=1;
UPDATE library.photo_locations SET verified_at='2026' WHERE id=1;
UPDATE library.clients SET enabled=true WHERE id=${job};`);
checked(false,'a download whose check is open');
mutate(kept('uncertain'));checked(true,'an uncertain photo that was kept');
mutate(kept('human'));checked(true,'a person that was kept');
mutate(`UPDATE library.receipts SET blake3=repeat('e',64) WHERE id=md5('asset')::uuid;`);checked(false,'other bytes than were judged');
mutate(`INSERT INTO library.processing_tasks(kind,state,file_id,requested_by,details) VALUES('caption','waiting',1,'owner','{}');`);
checked(true,'the owner asked');
