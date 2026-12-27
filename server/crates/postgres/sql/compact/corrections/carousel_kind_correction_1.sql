SELECT actor_type,actor_id,target_type,target_id,detail
         FROM (SELECT (detail->>'id')::bigint AS id,detail->>'actor_type' AS actor_type,actor AS actor_id,detail->>'action' AS action,detail->>'target_type' AS target_type,detail->>'target_id' AS target_id,detail->'detail' AS detail FROM library.events WHERE event_type='audit') audit_events WHERE action=$1 AND target_id=$2 LIMIT 2
