-- Back to the database without these indexes. No table, column, right or row changes.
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
SELECT 1/(:'before_encode'='16583d11a2e70df50960e09cf27fa4587aa8d793bf5a5192ebde2ae3ac195146')::int AS known \gset
DROP INDEX library.written_captions,library.unsaved_photos,library.job_tasks,library.asset_tasks,
 library.unread_folders,library.asset_evidence,library.post_jobs;
UPDATE library.settings SET document=jsonb_build_object('sha256','dab8fc3d04fa43543d706ff35fec42092712c88fde77275b93ef608524df1b1e'::text) WHERE id=-3;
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
SELECT 1/(:'after_encode'='dab8fc3d04fa43543d706ff35fec42092712c88fde77275b93ef608524df1b1e')::int AS reached \gset
COMMIT;
