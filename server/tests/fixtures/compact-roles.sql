DO $$
BEGIN
 IF current_database()<>'muselens_review' OR current_setting('listen_addresses')<>'' THEN
   RAISE EXCEPTION 'Disconnected review fixture only';
 END IF;
END $$;
CREATE ROLE muselens_runtime LOGIN;
CREATE ROLE muselens_backup LOGIN;
REVOKE CREATE,TEMP ON DATABASE muselens_review FROM PUBLIC;
