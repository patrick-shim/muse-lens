-- A job that never started only says that its profile is to be collected. It starts with
-- the settings, name and folder that apply now, and not with those of the day it was made.
-- An app that asked for one profile gets it under the name that it asked for.
UPDATE library.jobs
SET config_revision_id = active.id,
    config_overrides_snapshot = profiles.overrides,
    job_type = CASE WHEN (active.document->'run'->>'rescan')::boolean THEN 'scan' ELSE 'sync' END,
    profile_snapshot = jsonb_build_object('id', profiles.id, 'username', coalesce(campaigns.profile_username, profiles.username),
        'folder', profiles.download_folder_name)
FROM library.profiles, library.settings active, library.campaigns
WHERE campaigns.id = $1 AND jobs.campaign_id = campaigns.id AND jobs.state = 'queued' AND jobs.started_at IS NULL
    AND profiles.id = jobs.profile_id AND profiles.download_folder_name IS NOT NULL
    AND active.category = 'policy' AND active.name = 'download' AND active.active
    AND (jobs.config_revision_id, jobs.config_overrides_snapshot,
         jobs.profile_snapshot->>'username', jobs.profile_snapshot->>'folder')
        IS DISTINCT FROM (active.id, profiles.overrides, coalesce(campaigns.profile_username, profiles.username), profiles.download_folder_name)
