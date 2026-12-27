INSERT INTO library.campaigns
         (id,agent_id,profile_username,config_revision_id,storage_location_key,profile_count,created_at,state)
         SELECT $1,$2,$3,active.id,j.storage_location_key,1,clock_timestamp(),'open'
         FROM library.jobs j JOIN library.settings active ON active.category='policy' AND active.name='download' AND active.active
         WHERE j.id=$4
