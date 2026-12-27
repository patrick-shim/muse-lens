SELECT detail->'verified_expected_assets' FROM (SELECT (detail->>'id')::bigint AS id,detail->>'actor_type' AS actor_type,actor AS actor_id,detail->>'action' AS action,detail->>'target_type' AS target_type,detail->>'target_id' AS target_id,detail->'detail' AS detail FROM library.events WHERE event_type='audit') audit_events
         WHERE action = 'post.carousel.reopen' AND target_type = 'post' AND target_id = $1
         LIMIT 2
