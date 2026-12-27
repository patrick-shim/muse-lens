-- The product version that the database reports, after each release and on the way back.
-- psql -X -v product_version=0.00.11 -v product_build=160 -v previous_version=0.00.10
--  -v previous_build=159 -v schema_digest=<compact/identity.sha256> -f product-release.sql
-- Going back is the same call with the two versions exchanged. Leave both previous
-- values empty for a database without a version. Repeating a call changes nothing.
-- Earlier rows stay as history with active=false. Only the active one is the version.
-- After a schema change run it after the change, and on the way back before it.
-- Use verify-full TLS and the existing restricted migration or runtime principal.
\set ON_ERROR_STOP on
BEGIN;
SET LOCAL search_path=pg_catalog;
SET LOCAL statement_timeout='120s';
SET LOCAL lock_timeout='5s';
SELECT set_config('scrapper.release.version', :'product_version', true),
       set_config('scrapper.release.build', :'product_build', true),
       set_config('scrapper.release.previous_version', :'previous_version', true),
       set_config('scrapper.release.previous_build', :'previous_build', true),
       set_config('scrapper.release.digest', :'schema_digest', true);
DO $release$
DECLARE
    version text := current_setting('scrapper.release.version');
    build bigint := current_setting('scrapper.release.build')::bigint;
    previous_version text := nullif(current_setting('scrapper.release.previous_version'),'');
    previous_build bigint := nullif(current_setting('scrapper.release.previous_build'),'')::bigint;
    expected_digest text := current_setting('scrapper.release.digest');
    actual_digest text;
    expected_document jsonb;
    previous_document jsonb;
    current_document jsonb;
    -- A rehearsal runs on a copy that only the local socket reaches.
    rehearsal boolean := current_database()='instagram_scrapper_db_dev' AND inet_server_addr() IS NULL;
BEGIN
    IF version !~ '^[0-9]{1,4}(\.[0-9]{1,4}){2}$' OR build NOT BETWEEN 1 AND 2147483647
       OR (previous_version IS NULL) <> (previous_build IS NULL)
       OR previous_version !~ '^[0-9]{1,4}(\.[0-9]{1,4}){2}$'
       OR expected_digest !~ '^[0-9a-f]{64}$' THEN
        RAISE EXCEPTION 'Release needs a version and build, the ones before and the schema digest';
    END IF;
    IF (current_database() <> 'instagram_scrapper_db' AND NOT rehearsal)
       OR current_setting('server_version_num')::int/10000 <> 18
       OR current_setting('server_encoding') <> 'UTF8' OR pg_is_in_recovery()
       OR session_user <> current_user
       OR current_user NOT IN ('instagram_runtime','instagram_migration')
       OR NOT (rehearsal OR EXISTS(SELECT FROM pg_stat_ssl WHERE pid=pg_backend_pid() AND ssl))
       OR EXISTS(SELECT FROM pg_roles WHERE rolname=current_user
          AND (rolsuper OR rolcreaterole OR rolcreatedb OR rolreplication OR rolbypassrls))
       OR EXISTS(SELECT FROM pg_auth_members
          WHERE member=current_user::regrole OR roleid=current_user::regrole)
       OR current_setting('transaction_read_only') <> 'off' THEN
        RAISE EXCEPTION 'Release requires the dedicated writable PostgreSQL identity and TLS';
    END IF;
    IF NOT pg_try_advisory_xact_lock(1144711903::bigint) THEN
        RAISE EXCEPTION 'Another schema, backup, privilege or release operation is active';
    END IF;
    IF (SELECT count(*) FROM pg_namespace
        WHERE nspname NOT LIKE 'pg_%' AND nspname NOT IN ('information_schema','public')) <> 1
       OR NOT EXISTS(SELECT FROM pg_namespace WHERE nspname='library')
       OR (SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
           WHERE n.nspname NOT LIKE 'pg_%' AND n.nspname<>'information_schema'
             AND c.relkind IN ('r','p','f')) <> 18 THEN
        RAISE EXCEPTION 'Release requires the exact compact library database';
    END IF;
    IF NOT has_schema_privilege('library','USAGE')
       OR NOT has_table_privilege('library.settings','SELECT')
       OR NOT has_table_privilege('library.settings','INSERT')
       OR NOT has_table_privilege('library.settings','UPDATE') THEN
        RAISE EXCEPTION 'Release requires existing settings SELECT, INSERT and UPDATE privileges';
    END IF;
    -- Fence concurrent settings writers.
    LOCK TABLE library.settings IN SHARE ROW EXCLUSIVE MODE;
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
SELECT encode(sha256(convert_to(string_agg(item,E'\n' ORDER BY item COLLATE "C"),'UTF8')),'hex') INTO actual_digest FROM items;

    IF actual_digest IS DISTINCT FROM expected_digest
       OR (SELECT count(*) FROM library.settings WHERE category='deployment' AND name='schema') <> 1
       OR NOT EXISTS(SELECT FROM library.settings WHERE id=-3 AND category='deployment'
          AND name='schema' AND revision_no=1 AND active
          AND document=jsonb_build_object('sha256',expected_digest)) THEN
        RAISE EXCEPTION 'Compact schema identity or immutable schema revision differs';
    END IF;
    expected_document := jsonb_build_object('version',version,'build',build);
    previous_document := jsonb_build_object('version',previous_version,'build',previous_build);
    SELECT document INTO current_document FROM library.settings
     WHERE category='deployment' AND name='product' AND active;
    IF current_document IS NULL THEN
        IF previous_version IS NOT NULL
           OR EXISTS(SELECT FROM library.settings WHERE id=-4 OR category='deployment' AND name='product') THEN
            RAISE EXCEPTION 'The database has no active version; no row was changed';
        END IF;
        INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at,active)
        VALUES(-4,'deployment','product',1,expected_document,current_user,transaction_timestamp(),true);
    ELSIF current_document <> expected_document THEN
        IF previous_version IS NULL OR current_document <> previous_document THEN
            RAISE EXCEPTION 'The database reports %, not the version before; no row was changed',current_document;
        END IF;
        UPDATE library.settings SET active=false WHERE category='deployment' AND name='product' AND active;
        -- Below zero, like the other records that no person made.
        INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at,activated_at,activated_by,active)
        SELECT (SELECT least(min(id),-4)-1 FROM library.settings),'deployment','product',max(revision_no)+1,expected_document,current_user,
               transaction_timestamp(),transaction_timestamp(),current_user,true
          FROM library.settings WHERE category='deployment' AND name='product';
    END IF;
    IF (SELECT count(*) FROM library.settings WHERE category='deployment' AND name='product'
        AND active AND document=expected_document) <> 1 THEN
        RAISE EXCEPTION 'Product release readback failed';
    END IF;
END
$release$;
SELECT category,name,revision_no,document,active
FROM library.settings WHERE category='deployment' AND name='product' ORDER BY revision_no;
COMMIT;
