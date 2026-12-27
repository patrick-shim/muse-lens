SELECT slot::smallint FROM generate_series(1,$2::integer) AS slot
             WHERE NOT EXISTS (
                 SELECT FROM library.job_runs
                 WHERE state IN ('leased','running') AND (agent_id=$1 OR browser_slot=slot)
             ) ORDER BY slot LIMIT 1
