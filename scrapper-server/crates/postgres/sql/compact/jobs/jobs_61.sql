INSERT INTO library.campaigns
         (id,agent_id,profile_username,config_revision_id,storage_location_key,profile_count,
          state,exhausted_at,created_at)
         VALUES($1,$2,$3,$4,$5,$6,
                CASE WHEN $7 THEN 'exhausted' ELSE 'open' END,
                CASE WHEN $7 THEN clock_timestamp() END,clock_timestamp())
