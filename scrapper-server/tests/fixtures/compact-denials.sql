SET LOCAL ROLE instagram_runtime;
DO $$
BEGIN
 BEGIN
  UPDATE library.events SET id=DEFAULT;
  RAISE EXCEPTION 'History rewrite accepted';
 EXCEPTION WHEN SQLSTATE '55000' THEN NULL; END;
 BEGIN
  DELETE FROM library.captions;
  RAISE EXCEPTION 'Caption deletion accepted';
 EXCEPTION WHEN insufficient_privilege THEN NULL; END;
 BEGIN
  PERFORM setval('library.events_id_seq',99);
  RAISE EXCEPTION 'Sequence reset accepted';
 EXCEPTION WHEN insufficient_privilege THEN NULL; END;
 BEGIN
  ALTER TABLE library.events DISABLE TRIGGER protect_events;
  RAISE EXCEPTION 'DDL accepted';
 EXCEPTION WHEN insufficient_privilege THEN NULL; END;
END $$;
SET LOCAL ROLE instagram_backup;
DO $$
BEGIN
 PERFORM id FROM library.events LIMIT 1;
 PERFORM last_value FROM library.events_id_seq;
 BEGIN
  PERFORM library.next_history_id('instagram_ingest.scan_runs_id_seq');
  RAISE EXCEPTION 'Backup execution accepted';
 EXCEPTION WHEN insufficient_privilege THEN NULL; END;
 BEGIN
  UPDATE library.profiles SET id=id;
  RAISE EXCEPTION 'Backup mutation accepted';
 EXCEPTION WHEN insufficient_privilege THEN NULL; END;
END $$;
