-- A run of all that goes on, with what a job of it needs, and the last place in its order.
SELECT campaigns.config_revision_id, campaigns.storage_location_key, revisions.document,
    (SELECT coalesce(max(jobs.campaign_position), 0) FROM library.jobs WHERE jobs.campaign_id = campaigns.id) AS last
FROM library.campaigns
JOIN library.settings revisions ON revisions.id = campaigns.config_revision_id
WHERE campaigns.id = $1 AND campaigns.agent_id = $2 AND campaigns.state = 'open' AND campaigns.profile_username IS NULL
