-- Why the app cannot get another job of this run of all profiles while it holds $2.
SELECT CASE
    WHEN jobs.state = 'cancelled' THEN 'claim_profile_unavailable'
    -- Its uploads are being processed right now, so it could not be ended yet.
    WHEN jobs.state IN ('queued', 'paused')
        AND (NOT profiles.enabled OR profiles.archived_at IS NOT NULL OR profiles.deleted_at IS NOT NULL)
        THEN 'claim_processing'
END
FROM library.jobs
JOIN library.campaigns ON campaigns.id = jobs.campaign_id AND campaigns.profile_username IS NULL
JOIN library.profiles ON profiles.id = jobs.profile_id
WHERE jobs.campaign_id = $1 AND jobs.id = $2
