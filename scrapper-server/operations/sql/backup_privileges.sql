-- Effective read-only acceptance for the database-wide backup role.
-- Every present user relation must be readable. Optional future relations,
-- including the Scanner candidate view, become mandatory when they exist.

WITH
role_identity AS (
    SELECT oid,rolsuper,rolcreaterole,rolcreatedb,rolreplication,rolbypassrls
      FROM pg_catalog.pg_roles
     WHERE rolname=current_user
),
user_namespaces AS (
    SELECT oid,nspname
      FROM pg_catalog.pg_namespace
     WHERE nspname NOT IN ('pg_catalog','information_schema')
       AND nspname NOT LIKE 'pg_toast%'
       AND nspname NOT LIKE 'pg_temp_%'
       AND nspname NOT LIKE 'pg_toast_temp_%'
),
user_relations AS (
    SELECT relation.oid
      FROM pg_catalog.pg_class AS relation
      JOIN user_namespaces AS namespace
        ON namespace.oid=relation.relnamespace
     WHERE relation.relkind IN ('r','p','v','m','f')
),
user_sequences AS (
    SELECT relation.oid
      FROM pg_catalog.pg_class AS relation
      JOIN user_namespaces AS namespace
        ON namespace.oid=relation.relnamespace
     WHERE relation.relkind='S'
),
user_routines AS (
    SELECT routine.oid,routine.proowner,routine.proacl,routine.prorettype
      FROM pg_catalog.pg_proc AS routine
      JOIN user_namespaces AS namespace
        ON namespace.oid=routine.pronamespace
),
permitted_public_trigger_routines AS (
    SELECT routine.oid
      FROM user_routines AS routine
     WHERE routine.prorettype IN ('trigger'::pg_catalog.regtype,
                                  'event_trigger'::pg_catalog.regtype)
       AND pg_catalog.has_function_privilege(
               current_user,routine.oid,'EXECUTE'
           )
       AND NOT pg_catalog.has_function_privilege(
               current_user,routine.oid,'EXECUTE WITH GRANT OPTION'
           )
       AND NOT EXISTS (
           SELECT 1
             FROM pg_catalog.aclexplode(
                      COALESCE(
                          routine.proacl,
                          pg_catalog.acldefault('f',routine.proowner)
                      )
                  ) AS acl
            WHERE acl.grantee=(SELECT oid FROM role_identity)
              AND acl.privilege_type='EXECUTE'
       )
       AND EXISTS (
           SELECT 1
             FROM pg_catalog.aclexplode(
                      COALESCE(
                          routine.proacl,
                          pg_catalog.acldefault('f',routine.proowner)
                      )
                  ) AS acl
            WHERE acl.grantee=0
              AND acl.privilege_type='EXECUTE'
              AND NOT acl.is_grantable
       )
),
standalone_user_types AS (
    SELECT type.oid,type.typowner
      FROM pg_catalog.pg_type AS type
      JOIN user_namespaces AS namespace
        ON namespace.oid=type.typnamespace
     WHERE type.typrelid=0
       AND NOT EXISTS (
           SELECT 1
             FROM pg_catalog.pg_type AS element
            WHERE element.typarray=type.oid
       )
),
large_objects AS (
    SELECT oid,lomowner
      FROM pg_catalog.pg_largeobject_metadata
),
violations(check_name) AS (
    SELECT 'identity'
     WHERE current_user<>'instagram_backup'
        OR (SELECT count(*) FROM role_identity)<>1
        OR EXISTS (
            SELECT 1 FROM role_identity
             WHERE rolsuper OR rolcreaterole OR rolcreatedb
                OR rolreplication OR rolbypassrls
        )
    UNION ALL
    SELECT 'membership'
     WHERE EXISTS (
        SELECT 1
          FROM pg_catalog.pg_auth_members AS membership
         WHERE membership.member=(SELECT oid FROM role_identity)
            OR membership.roleid=(SELECT oid FROM role_identity)
     )
    UNION ALL
    SELECT 'database'
     WHERE NOT pg_catalog.has_database_privilege(
                   current_user,current_database(),'CONNECT'
               )
        OR pg_catalog.has_database_privilege(
                   current_user,current_database(),'CREATE'
               )
        OR pg_catalog.has_database_privilege(
                   current_user,current_database(),'TEMPORARY'
               )
        OR pg_catalog.has_database_privilege(
                   current_user,current_database(),'CONNECT WITH GRANT OPTION'
               )
        OR pg_catalog.has_database_privilege(
                   current_user,current_database(),'CREATE WITH GRANT OPTION'
               )
        OR pg_catalog.has_database_privilege(
                   current_user,current_database(),
                   'TEMPORARY WITH GRANT OPTION'
               )
    UNION ALL
    SELECT 'schema'
     WHERE EXISTS (
        SELECT 1
          FROM user_namespaces AS namespace
         WHERE NOT pg_catalog.has_schema_privilege(
                       current_user,namespace.oid,'USAGE'
                   )
            OR pg_catalog.has_schema_privilege(
                       current_user,namespace.oid,'CREATE'
                   )
            OR pg_catalog.has_schema_privilege(
                       current_user,namespace.oid,'USAGE WITH GRANT OPTION'
                   )
            OR pg_catalog.has_schema_privilege(
                       current_user,namespace.oid,'CREATE WITH GRANT OPTION'
                   )
     )
    UNION ALL
    SELECT 'relation'
     WHERE EXISTS (
        SELECT 1
          FROM user_relations AS relation
         WHERE NOT pg_catalog.has_table_privilege(
                       current_user,relation.oid,'SELECT'
                   )
            OR pg_catalog.has_table_privilege(
                       current_user,relation.oid,'INSERT'
                   )
            OR pg_catalog.has_table_privilege(
                       current_user,relation.oid,'UPDATE'
                   )
            OR pg_catalog.has_table_privilege(
                       current_user,relation.oid,'DELETE'
                   )
            OR pg_catalog.has_table_privilege(
                       current_user,relation.oid,'TRUNCATE'
                   )
            OR pg_catalog.has_table_privilege(
                       current_user,relation.oid,'REFERENCES'
                   )
            OR pg_catalog.has_table_privilege(
                       current_user,relation.oid,'TRIGGER'
                   )
            OR pg_catalog.has_table_privilege(
                       current_user,relation.oid,'MAINTAIN'
                   )
            OR pg_catalog.has_table_privilege(
                       current_user,relation.oid,'SELECT WITH GRANT OPTION'
                   )
     )
    UNION ALL
    SELECT 'column'
     WHERE EXISTS (
        SELECT 1
          FROM user_relations AS relation
          JOIN pg_catalog.pg_attribute AS attribute
            ON attribute.attrelid=relation.oid
         WHERE attribute.attnum>0
           AND NOT attribute.attisdropped
           AND (
               pg_catalog.has_column_privilege(
                   current_user,attribute.attrelid,attribute.attnum,'INSERT'
               )
               OR pg_catalog.has_column_privilege(
                   current_user,attribute.attrelid,attribute.attnum,'UPDATE'
               )
               OR pg_catalog.has_column_privilege(
                   current_user,attribute.attrelid,attribute.attnum,'REFERENCES'
               )
               OR pg_catalog.has_column_privilege(
                   current_user,attribute.attrelid,attribute.attnum,
                   'SELECT WITH GRANT OPTION'
               )
           )
     )
    UNION ALL
    SELECT 'sequence'
     WHERE EXISTS (
        SELECT 1
          FROM user_sequences AS sequence
         WHERE NOT pg_catalog.has_sequence_privilege(
                       current_user,sequence.oid,'SELECT'
                   )
            OR pg_catalog.has_sequence_privilege(
                       current_user,sequence.oid,'USAGE'
                   )
            OR pg_catalog.has_sequence_privilege(
                       current_user,sequence.oid,'UPDATE'
                   )
            OR pg_catalog.has_sequence_privilege(
                       current_user,sequence.oid,'SELECT WITH GRANT OPTION'
                   )
     )
    UNION ALL
    SELECT 'routine'
     WHERE EXISTS (
        SELECT 1
          FROM user_routines AS routine
         WHERE pg_catalog.has_function_privilege(
                   current_user,routine.oid,'EXECUTE'
               )
           AND routine.oid NOT IN (
                   SELECT oid FROM permitted_public_trigger_routines
               )
     )
    UNION ALL
    SELECT 'large-object'
     WHERE EXISTS (
        SELECT 1
          FROM large_objects AS object
         WHERE object.lomowner=(SELECT oid FROM role_identity)
            OR NOT pg_catalog.has_largeobject_privilege(
                       current_user,object.oid,'SELECT'
                   )
            OR pg_catalog.has_largeobject_privilege(
                       current_user,object.oid,'UPDATE'
                   )
            OR pg_catalog.has_largeobject_privilege(
                       current_user,object.oid,'SELECT WITH GRANT OPTION'
                   )
     )
    UNION ALL
    SELECT 'owned-object'
     WHERE EXISTS (
        SELECT 1
          FROM pg_catalog.pg_shdepend AS dependency
         WHERE dependency.refclassid='pg_catalog.pg_authid'::regclass
           AND dependency.refobjid=(SELECT oid FROM role_identity)
           AND dependency.deptype='o'
     )
    UNION ALL
    SELECT 'type-owner'
     WHERE EXISTS (
        SELECT 1
          FROM standalone_user_types AS type
         WHERE type.typowner=(SELECT oid FROM role_identity)
     )
)
SELECT CASE WHEN count(*)=0 THEN 'backup-matrix-ok'
            ELSE 'backup-matrix-fail:' ||
                 string_agg(check_name,',' ORDER BY check_name)
       END
  FROM violations;
