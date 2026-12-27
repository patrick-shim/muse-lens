SELECT CASE WHEN jobs.started_at = jobs.created_at THEN jobs.created_at ELSE campaigns.created_at END
FROM library.jobs jobs JOIN library.campaigns campaigns ON campaigns.id = jobs.campaign_id WHERE jobs.id = $1
