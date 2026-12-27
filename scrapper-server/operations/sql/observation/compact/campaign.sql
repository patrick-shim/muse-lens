SELECT campaigns.id AS campaign_id,campaigns.state AS campaign_state,
       campaigns.profile_username,campaigns.profile_count,
       jobs.id AS job_id,jobs.state AS job_state,jobs.cancel_requested,
       jobs.storage_location_key AS job_storage_location_key,
       campaigns.storage_location_key AS campaign_storage_location_key,
       jobs.config_revision_id,jobs.config_overrides_snapshot,revisions.document,revisions.document_sha256,
       campaigns.config_revision_id AS original_revision_id,
       original.document AS original_document,original.document_sha256 AS original_document_sha256,
       sessions.discovery_closed,sessions.reached_end,
       sessions.browser_sealed_at IS NOT NULL AS browser_sealed
FROM library.campaigns campaigns
JOIN library.jobs jobs ON jobs.campaign_id=campaigns.id
JOIN (SELECT * FROM library.settings WHERE category='policy' AND name='download') revisions ON revisions.id=jobs.config_revision_id
JOIN (SELECT * FROM library.settings WHERE category='policy' AND name='download') original ON original.id=campaigns.config_revision_id
LEFT JOIN (SELECT id AS job_id,current_run_id AS run_id,discovery_closed,reached_end,browser_sealed_at FROM library.jobs WHERE current_run_id IS NOT NULL) sessions ON sessions.job_id=jobs.id
WHERE campaigns.id=$1 AND jobs.profile_id=$2 LIMIT 2
