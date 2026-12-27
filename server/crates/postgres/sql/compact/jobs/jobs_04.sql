WITH latest AS (
    SELECT target_id, created_at, detail
    FROM (SELECT id,occurred_at AS created_at,actor AS actor_id,detail->>'action' AS action,detail->>'target_type' AS target_type,detail->>'target_id' AS target_id,detail->'detail' AS detail FROM library.events WHERE event_type='audit')
    WHERE action = 'campaign.create'
      AND target_type = 'campaign'
      AND detail->'profile_username' = 'null'::jsonb
      AND detail ? 'selected_profile_count'
    ORDER BY id DESC
    LIMIT 1
)
SELECT jsonb_build_object(
    'campaign_id', latest.target_id,
    'created_at', latest.created_at,
    'scheduled_count', latest.detail->'profile_count',
    'skipped_profiles', COALESCE(
        (SELECT jsonb_agg(profile ORDER BY profile)
         FROM (SELECT id,occurred_at AS created_at,actor AS actor_id,detail->>'action' AS action,detail->>'target_type' AS target_type,detail->>'target_id' AS target_id,detail->'detail' AS detail FROM library.events WHERE event_type='audit') AS skips
         CROSS JOIN LATERAL jsonb_array_elements_text(skips.detail->'profiles') AS names(profile)
         WHERE skips.target_id = latest.target_id
           AND skips.target_type = 'campaign'
           AND skips.action = 'campaign.skip_unfinished_profiles'),
        '[]'::jsonb)
)
FROM latest

