-- Invoker privilege proof. Structural identity is verified separately.
WITH objects AS (
 SELECT c.oid, c.relname,
   c.relkind='r' AND c.relname<>'storage_roots' AS writable,
   c.relkind='r' AND c.relname NOT IN ('events','captions','photo_links') AS mutable
 FROM pg_class c WHERE c.relnamespace='library'::regnamespace AND relkind IN ('r','v')
)
SELECT current_user='muselens_runtime'
 AND NOT EXISTS(SELECT FROM pg_roles WHERE rolname=current_user AND
   (rolsuper OR rolcreaterole OR rolcreatedb OR rolreplication OR rolbypassrls))
 AND NOT EXISTS(SELECT FROM pg_auth_members WHERE member=current_user::regrole OR roleid=current_user::regrole)
 AND NOT EXISTS(SELECT FROM pg_shdepend WHERE refclassid='pg_authid'::regclass AND refobjid=current_user::regrole AND deptype='o')
 AND NOT has_database_privilege(current_database(),'CREATE,TEMPORARY,CONNECT WITH GRANT OPTION')
 AND has_schema_privilege('library','USAGE')
 AND NOT EXISTS(SELECT FROM pg_namespace WHERE nspname NOT LIKE 'pg_%'
     AND has_schema_privilege(oid,'CREATE,USAGE WITH GRANT OPTION'))
 AND (SELECT count(*) FROM objects)=21
 AND NOT EXISTS(SELECT FROM objects WHERE NOT has_table_privilege(oid,'SELECT')
    OR has_table_privilege(oid,'INSERT')<>writable OR has_table_privilege(oid,'UPDATE')<>mutable
    OR has_table_privilege(oid,'DELETE')<>(relname='clients')
    OR has_table_privilege(oid,'DELETE WITH GRANT OPTION,TRUNCATE,REFERENCES,TRIGGER,MAINTAIN,SELECT WITH GRANT OPTION,INSERT WITH GRANT OPTION,UPDATE WITH GRANT OPTION'))
 AND NOT EXISTS(SELECT FROM objects o JOIN pg_attribute a ON a.attrelid=o.oid
   WHERE a.attnum>0 AND NOT a.attisdropped AND (
     has_column_privilege(o.oid,a.attnum,'UPDATE')<>(o.mutable OR (o.relname='events' AND a.attname='id'))
     OR has_column_privilege(o.oid,a.attnum,'INSERT')<>o.writable
     OR has_column_privilege(o.oid,a.attnum,'REFERENCES,UPDATE WITH GRANT OPTION,INSERT WITH GRANT OPTION,SELECT WITH GRANT OPTION')))
 AND NOT EXISTS(SELECT FROM pg_class WHERE relnamespace='library'::regnamespace AND relkind='S'
   AND (NOT has_sequence_privilege(oid,'USAGE') OR has_sequence_privilege(oid,'SELECT,UPDATE,USAGE WITH GRANT OPTION')))
 AND NOT EXISTS(SELECT FROM pg_proc WHERE pronamespace='library'::regnamespace
   AND (prosecdef OR has_function_privilege(oid,'EXECUTE WITH GRANT OPTION')
   OR has_function_privilege(oid,'EXECUTE')<>(proname IN ('portable_key','fact_detail','append_fact','next_history_id',
        'activate_policy','caption_eligible','claim_caption','complete_caption','save_caption','choose_caption',
        'regenerate_caption','cancel_caption','lock_captions','carry_caption','link_edited_photo',
        'portable_path','moving_place','moving_name','moving_at','publication_of','publishing_at','name_taken','lock_folder','request_move','other_copy','claim_move','move_step','close_move',
        'record_paths','request_connection','connection_state','accept_connection','decline_connection'))))
