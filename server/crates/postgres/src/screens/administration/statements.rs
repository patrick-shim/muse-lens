//! What the dashboard reads.
pub(super) const DASHBOARD: &str = "SELECT
 (SELECT count(*) FROM library.profiles WHERE settings_updated_at IS NOT NULL AND enabled AND deleted_at IS NULL AND archived_at IS NULL) AS enabled_profiles,
 (SELECT count(*) FROM library.clients WHERE kind='desktop' AND enabled) AS enabled_agents,
 (SELECT count(*) FROM library.jobs WHERE state IN ('queued','leased','running','paused')) AS active_jobs,
 (SELECT count(*) FROM library.job_runs WHERE state IN ('leased','running') AND lease_expires_at<=clock_timestamp()) AS expired_leases";
pub(super) const RECENT_JOBS: &str = "SELECT to_jsonb(r) FROM (
 SELECT j.id,j.job_type,j.state,j.created_at,p.username FROM library.jobs j
 JOIN library.profiles p ON p.id=j.profile_id ORDER BY j.created_at DESC,j.id LIMIT 15) r";
pub(super) const AUDITS: &str = "SELECT to_jsonb(r) FROM (
 SELECT id,detail->>'actor_type' AS actor_type,actor AS actor_id,detail->>'action' AS action,
 detail->>'target_type' AS target_type,detail->>'target_id' AS target_id,detail->'detail' AS detail,
 occurred_at AS created_at FROM library.events WHERE event_type='audit'
 ORDER BY occurred_at DESC,id DESC LIMIT $1) r";
