UPDATE library.posts AS t SET status='complete',
    completed_at=$1,
    updated_at=$2 WHERE (t.id IN (
                    SELECT post_id FROM (SELECT t.job_id AS job_id,t.scan_id AS scan_id,t.post_id AS post_id,t.discovery_position AS discovery_position,t.discovery_disposition AS discovery_disposition,t.frontier_member AS frontier_member,t.job_state AS job_state,t.date_action AS date_action,t.published_at_utc AS published_at_utc,t.publication_calendar_date AS publication_calendar_date,t.inspected_at AS inspected_at,t.carousel_complete AS carousel_complete,t.expected_assets AS expected_assets,t.created_at AS created_at,t.updated_at AS updated_at,t.defer_stage AS defer_stage,t.defer_reason AS defer_reason,t.deferred_at AS deferred_at,t.membership_state AS membership_state FROM library.job_posts t WHERE TRUE) AS job_post_states
                     WHERE job_id=$3 AND job_state='accepted'
                )) AND (TRUE)
