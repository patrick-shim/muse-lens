SELECT
    profiles.id::bigint AS id,
    profiles.username,
    profiles.download_folder_name AS folder,
    settings.selection_weight::bigint AS selection_weight,
    settings.overrides,
    settings.last_successful_sync_at
FROM
    library.profiles profiles
    JOIN library.profiles settings ON settings.id = profiles.id
WHERE
    settings.enabled
    AND settings.archived_at IS NULL
    AND settings.deleted_at IS NULL
    AND ($1::text IS NULL
        OR profiles.username = $1)
ORDER BY
    settings.display_order,
    profiles.id
-- No other change of these profiles, and yet the worker may note that their last job is done. It
-- holds that job then, and this claim wants the job next: with FOR SHARE both waited forever.
FOR KEY SHARE OF profiles,
    settings
