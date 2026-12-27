-- The caller owns the transaction. Fresh, disconnected candidate only.
DO $$
BEGIN
    IF current_database() <> 'scrapper_u10_review'
       OR current_setting('listen_addresses') <> ''
       OR current_setting('server_version_num')::integer/10000 <> 18
       OR current_setting('server_encoding') <> 'UTF8'
       OR to_regnamespace('library') IS NOT NULL
       OR EXISTS (SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
                  WHERE n.nspname NOT LIKE 'pg_%' AND n.nspname NOT IN ('information_schema','old_library','instagram_control','instagram_ingest','media_catalog')
                  AND c.relkind IN ('r','p','f'))
    THEN RAISE EXCEPTION 'Expected an empty, disconnected U10 candidate'; END IF;
END $$;
