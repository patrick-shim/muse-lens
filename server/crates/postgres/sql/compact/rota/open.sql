-- The collection from the profile $1 alone that the computer $2 asked for and that is not over.
SELECT jobs.campaign_id AS campaign, jobs.id AS job
FROM library.jobs JOIN library.campaigns ON campaigns.id = jobs.campaign_id
WHERE jobs.profile_id = $1 AND jobs.state IN ('queued', 'leased', 'running', 'paused')
  AND jobs.browser_sealed_at IS NULL
  AND campaigns.agent_id = $2 AND campaigns.profile_username IS NOT NULL
