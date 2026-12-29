// Exercise the exact candidate SQL against the existing disconnected fixture.
import {readFileSync} from 'node:fs';
const text=['computers/admin_sessions/statements','screens/administration/statements','profiles/directory/statements','base/audit']
  .map((file)=>readFileSync(`crates/postgres/src/${file}.rs`,'utf8')).join('\n');
const statements=Object.fromEntries([...text.matchAll(/const (\w+): &str =\s*"([^"]+)";/g)]
  .map(([,name,sql])=>[name,sql]));
const lines=['SET LOCAL search_path=pg_catalog,library;'];
for(const [name,sql] of Object.entries(statements)){
  if(name==='LOCK')lines.push(sql+';');
  else lines.push('PREPARE dir_'+name+' AS '+sql+';');
}
if(Object.keys(statements).length!==26) throw Error('Review directory statement coverage');
lines.push(`PREPARE catalog AS ${readFileSync('crates/postgres/sql/compact/catalog_page.sql','utf8')};`);
lines.push(String.raw`
EXECUTE catalog(NULL,51);
EXECUTE dir_LOGIN(decode(repeat('aa',32),'hex'),'test',now()+interval '1 hour');
EXECUTE dir_LOGIN(decode(repeat('ab',32),'hex'),'expired',now()-interval '1 hour');
INSERT INTO clients(kind,token_sha256,created_at) VALUES ('enrollment',decode(repeat('ac',32),'hex'),now());
EXECUTE dir_SESSION(decode(repeat('aa',32),'hex')) \gset
EXECUTE dir_SESSION(decode(repeat('ab',32),'hex'));
EXECUTE dir_SESSION(decode(repeat('ac',32),'hex'));
EXECUTE dir_LOGOUT(decode(repeat('aa',32),'hex'));
UPDATE clients SET last_seen_at='2000-01-01' WHERE token_sha256 IS NOT NULL;
EXECUTE dir_SESSION(decode(repeat('aa',32),'hex'));
EXECUTE dir_SESSION(decode(repeat('ab',32),'hex'));
EXECUTE dir_SESSION(decode(repeat('ac',32),'hex'));
EXECUTE dir_LOGOUT(decode(repeat('ac',32),'hex'));
SELECT setval('library.profiles_id_seq',10);
EXECUTE dir_CREATE('demo','Folder','2026') \gset
EXECUTE dir_INITIALIZE(:id,TRUE,7,'test');
EXECUTE dir_CURRENT(:id);
EXECUTE dir_RENAME('demo','Folder','2026',:id);
EXECUTE dir_UPDATE(TRUE,2,9,'{}','test',:id,1);
EXECUTE dir_UPDATE(FALSE,3,1,'{}','test',:id,1);
EXECUTE dir_LOCKED_PLAN(ARRAY[:id,1]::bigint[]);
EXECUTE dir_PLAN(ARRAY[:id,1]::bigint[]);
EXECUTE dir_UNFINISHED(ARRAY[1]::bigint[]) \gset
SELECT 1/(:unfinished_jobs=1)::int;
EXECUTE dir_DELETE('test',ARRAY[:id,1]::bigint[]);
EXECUTE dir_RETAINED('demo');
EXECUTE dir_RESTORE(TRUE,9,'test',:id);
EXECUTE dir_FOLDERS(:id);
EXECUTE dir_CREATE('kept','Kept','2026') \gset kept_
EXECUTE dir_INITIALIZE(:kept_id,TRUE,1,'test');
EXECUTE dir_ARCHIVE('test',:kept_id);
EXECUTE dir_ARCHIVE('again',:kept_id);
EXECUTE dir_ELIGIBLE(0,'',50);
EXECUTE dir_AUDIT('admin','test','profile.reregister','profile',:id::text,'{}');
EXECUTE dir_AUDITS(50);
EXECUTE dir_DASHBOARD;
EXECUTE dir_RECENT_JOBS;
EXECUTE dir_LIST;
DO $$
BEGIN
 IF EXISTS(SELECT FROM clients WHERE token_sha256 IS NOT NULL AND last_seen_at<>'2000-01-01')
 OR EXISTS(SELECT FROM clients WHERE kind='enrollment' AND revoked_at IS NOT NULL)
 OR NOT EXISTS(SELECT FROM profiles WHERE username='demo' AND enabled AND selection_weight=9
   AND row_version=4 AND deleted_at IS NULL AND download_folder_name='Folder')
 OR EXISTS(SELECT FROM profiles WHERE id=1 AND deleted_at IS NOT NULL)
 OR NOT EXISTS(SELECT FROM profiles WHERE username='kept' AND NOT enabled AND archived_at IS NOT NULL
   AND deleted_at IS NULL AND row_version=2 AND updated_by='test')
 OR NOT EXISTS(SELECT FROM events WHERE event_type='audit' AND detail->>'action'='profile.reregister')
 THEN RAISE EXCEPTION 'Directory identity mismatch'; END IF;
 BEGIN
   UPDATE events SET actor='edited' WHERE event_type='audit';
   RAISE EXCEPTION 'Audit rewrite accepted';
 EXCEPTION WHEN SQLSTATE '55000' THEN NULL; END;
END $$;

`);
console.log(lines.join('\n'));
