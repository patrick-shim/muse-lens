SELECT agent_id,profile_username,state FROM library.campaigns WHERE id=$1 FOR UPDATE
