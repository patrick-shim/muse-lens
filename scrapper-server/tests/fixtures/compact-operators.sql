-- Only the disconnected, renamed --typed fixture. Caller supplies compact_sha256
-- from crates/postgres/sql/compact/identity.sha256 via psql --set.
DO $$
BEGIN
 IF current_database()<>'instagram_scrapper_db'
    OR current_setting('listen_addresses')<>''
    OR current_setting('server_version_num')::int/10000<>18
    OR current_user<>'postgres'
    OR (SELECT count(*) FROM library.settings WHERE id=-3)<>0 THEN
   RAISE EXCEPTION 'Disconnected empty operator fixture only';
 END IF;
END $$;
CREATE ROLE instagram_migration LOGIN;
GRANT CONNECT,CREATE ON DATABASE instagram_scrapper_db TO instagram_migration;
GRANT CONNECT ON DATABASE instagram_scrapper_db TO instagram_runtime,instagram_backup;
ALTER SCHEMA library OWNER TO instagram_migration;
DO $$
DECLARE object record;
BEGIN
 FOR object IN SELECT c.relname,c.relkind FROM pg_class c
   WHERE c.relnamespace='library'::regnamespace AND c.relkind IN ('r','p','v','S')
   ORDER BY CASE WHEN c.relkind='S' THEN 1 ELSE 0 END,c.relname LOOP
   EXECUTE format('ALTER %s library.%I OWNER TO instagram_migration',
     CASE object.relkind WHEN 'v' THEN 'VIEW' WHEN 'S' THEN 'SEQUENCE' ELSE 'TABLE' END,
     object.relname);
 END LOOP;
 FOR object IN SELECT p.proname,pg_get_function_identity_arguments(p.oid) arguments
   FROM pg_proc p WHERE p.pronamespace='library'::regnamespace LOOP
   EXECUTE format('ALTER FUNCTION library.%I(%s) OWNER TO instagram_migration',object.proname,object.arguments);
 END LOOP;
 FOR object IN SELECT typname FROM pg_type WHERE typnamespace='library'::regnamespace AND typtype='d' LOOP
   EXECUTE format('ALTER DOMAIN library.%I OWNER TO instagram_migration',object.typname);
 END LOOP;
END $$;
INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at,active)
VALUES(-3,'deployment','schema',1,jsonb_build_object('sha256',:'compact_sha256'),
       'fixture',transaction_timestamp(),true);
