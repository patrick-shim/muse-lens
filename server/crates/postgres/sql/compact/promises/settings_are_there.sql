-- The rules of the collection, the archive and the folders of the profiles are there.
SELECT 'policy' AS id WHERE NOT EXISTS (SELECT FROM library.settings WHERE category = 'policy' AND name = 'download' AND active)
UNION ALL SELECT 'archive' WHERE NOT EXISTS (SELECT FROM library.storage_roots WHERE enabled)
UNION ALL SELECT 'profile ' || id FROM library.profiles WHERE enabled AND (download_folder_name IS NULL OR settings_updated_at IS NULL)
