WITH job_uploads AS MATERIALIZED (
    SELECT id, details FROM library.processing_tasks WHERE kind='upload' AND job_id=$1
), job_reports AS MATERIALIZED (
    SELECT u.details, r.analysis
      FROM job_uploads u
      JOIN library.receipts r ON r.kind='asset' AND r.upload_id=u.id
     WHERE r.report_id IS NOT NULL AND r.analysis IS NOT NULL
)
SELECT count(*) FILTER (WHERE (r.details->>'byte_size')::bigint IS NOT NULL)::bigint AS uploads,
       COALESCE(sum((r.details->>'byte_size')::bigint),0)::bigint AS uploaded_bytes,
       count(*) FILTER (WHERE (r.details->>'byte_size')::bigint IS NOT NULL AND
           -- A photo that the owner chose is uploaded whatever the check says.
           (r.analysis->'report'->'analysis'->'wanted') IS DISTINCT FROM 'true'::jsonb AND
           ((r.analysis->'report')->'analysis'->>'decision'<>ALL(CASE runs.resolved_config->>'config_version'
                WHEN '5' THEN ARRAY['human','uncertain'] ELSE ARRAY['human'] END)
            OR ((r.analysis->'report')->'analysis'->>'decision'='human' AND (r.analysis->'report')->'analysis'->'had_error'<>'false'::jsonb)))::bigint AS ineligible_uploads
FROM job_reports r
JOIN library.job_runs runs ON runs.id=(r.analysis->>'run_id')::uuid
WHERE runs.resolved_config->>'config_version' IN ('4','5')
