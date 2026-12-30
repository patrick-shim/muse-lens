//! What the dashboard reads.
pub(super) const DASHBOARD: &str = "SELECT
 (SELECT count(*) FROM library.profiles WHERE settings_updated_at IS NOT NULL AND enabled AND deleted_at IS NULL AND archived_at IS NULL) AS enabled_profiles,
 (SELECT count(*) FROM library.clients WHERE kind='desktop' AND enabled) AS enabled_agents,
 (SELECT count(*) FROM library.jobs WHERE state IN ('queued','leased','running','paused')) AS active_jobs,
 (SELECT count(*) FROM library.job_runs WHERE state IN ('leased','running') AND lease_expires_at<=clock_timestamp()) AS expired_leases";
pub(super) const RECENT_JOBS: &str = "SELECT to_jsonb(r) FROM (
 SELECT j.id,j.job_type,j.state,j.created_at,p.username FROM library.jobs j
 JOIN library.profiles p ON p.id=j.profile_id ORDER BY j.created_at DESC,j.id LIMIT 15) r";
/// With the names that the owner knows: of the profile or the computer, and of the computer that
/// changed something.
pub(super) const AUDITS: &str = "SELECT to_jsonb(r) FROM (
 WITH latest AS (
  SELECT id,actor,detail,occurred_at FROM library.events WHERE event_type='audit'
  ORDER BY occurred_at DESC,id DESC LIMIT $1)
 SELECT latest.id,latest.detail->>'actor_type' AS actor_type,latest.actor AS actor_id,by.name AS actor_name,
 latest.detail->>'action' AS action,latest.detail->>'target_type' AS target_type,
 latest.detail->>'target_id' AS target_id,
 COALESCE(latest.detail->'detail'->>'username',latest.detail->'detail'->>'name',profile.username,computer.name) AS target_name,
 latest.detail->'detail' AS detail,latest.occurred_at AS created_at FROM latest
 LEFT JOIN library.clients by ON by.id::text=latest.actor
 LEFT JOIN library.jobs job ON job.id=CASE WHEN latest.detail->>'target_type'='job' THEN (latest.detail->>'target_id')::uuid END
 LEFT JOIN library.profiles profile ON profile.id=CASE WHEN latest.detail->>'target_type'='profile'
  THEN (latest.detail->>'target_id')::bigint ELSE job.profile_id END
 LEFT JOIN library.clients computer ON computer.id::text=latest.detail->>'target_id'
 ORDER BY latest.occurred_at DESC,latest.id DESC) r";
