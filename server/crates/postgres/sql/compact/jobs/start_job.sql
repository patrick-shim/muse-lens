-- The job begins now: it is for the posts until this moment. Equal times say so. A job
-- that started before this rule goes on with the time of its campaign.
UPDATE library.jobs SET created_at = statement_timestamp(), started_at = statement_timestamp()
WHERE id = $1 AND started_at IS NULL
