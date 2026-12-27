UPDATE library.job_runs runs
         SET state='interrupted',finished_at=clock_timestamp(),error_type='LeaseExpired',error_message='Client lease expired.'
         WHERE runs.id=$1 AND runs.job_id=$2 AND runs.state IN('leased','running')
           AND runs.lease_expires_at<=clock_timestamp()
           AND EXISTS(SELECT 1 FROM library.jobs jobs WHERE jobs.id=runs.job_id AND jobs.campaign_id=$3)
         RETURNING runs.fence_generation
