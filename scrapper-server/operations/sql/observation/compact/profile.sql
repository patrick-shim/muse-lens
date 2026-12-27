SELECT profiles.id, profiles.username, profiles.download_folder_name AS folder,
       COALESCE(settings.enabled,FALSE) AS enabled,
       settings.archived_at IS NOT NULL AS archived,
       settings.profile_id IS NOT NULL AND settings.deleted_at IS NULL AS managed,
       COALESCE(settings.overrides,'{}'::jsonb) AS overrides,
       revisions.id AS revision_id,revisions.document,revisions.document_sha256
FROM library.profiles profiles
LEFT JOIN (SELECT id AS profile_id,enabled,archived_at,deleted_at,overrides FROM library.profiles WHERE settings_updated_at IS NOT NULL) settings ON settings.profile_id=profiles.id
CROSS JOIN (SELECT id AS revision_id,active AS singleton FROM library.settings WHERE category='policy' AND name='download' AND active) active
JOIN (SELECT * FROM library.settings WHERE category='policy' AND name='download') revisions ON revisions.id=active.revision_id
WHERE profiles.username=$1 AND active.singleton
LIMIT 2
