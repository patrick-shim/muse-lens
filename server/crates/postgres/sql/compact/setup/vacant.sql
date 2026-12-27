-- A standard empty provisioned database may retain public and plpgsql only.
SELECT NOT EXISTS(SELECT FROM pg_namespace
 WHERE nspname NOT IN ('pg_catalog','information_schema','public') AND nspname !~ '^pg_')
 AND NOT EXISTS(SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
 WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND n.nspname !~ '^pg_')
 AND NOT EXISTS(SELECT FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace
 WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND n.nspname !~ '^pg_')
 AND NOT EXISTS(SELECT FROM pg_type t JOIN pg_namespace n ON n.oid=t.typnamespace
 WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND n.nspname !~ '^pg_')
 AND NOT EXISTS(SELECT FROM pg_extension WHERE extname<>'plpgsql')
 AND NOT EXISTS(SELECT FROM pg_largeobject_metadata)
 AND NOT EXISTS(SELECT FROM pg_foreign_server)
 AND NOT EXISTS(SELECT FROM pg_foreign_data_wrapper)
 AND NOT EXISTS(SELECT FROM pg_event_trigger)
 AND NOT EXISTS(SELECT FROM pg_publication)
 AND NOT EXISTS(SELECT FROM pg_subscription)
