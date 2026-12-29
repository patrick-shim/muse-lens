-- The slide $2 left its post before job $1 brought its photo, so nobody can bring it now. It ends
-- as one that is not kept, as `slides_left.sql` says of the slide. Without an analysis the reason
-- stands in its place.
UPDATE library.receipts SET state='filtered',terminal_at=clock_timestamp(),updated_at=clock_timestamp(),
    report_id=coalesce(report_id,id),
    analysis=coalesce(analysis,jsonb_build_object('left_post_at',clock_timestamp()))
WHERE kind='asset' AND job_id=$1 AND asset_id=$2 AND state IN ('awaiting_analysis','awaiting_upload')
RETURNING upload_id
