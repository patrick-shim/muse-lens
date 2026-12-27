SELECT reports.id,reports.receipt_id,reports.run_id,reports.policy_sha256,
       reports.report_sha256,
       reports.report->'analysis'->>'decision' AS decision,
       reports.report->'analysis'->'had_error' AS had_error,
       reports.report->'analysis'->'evidence'->'analysis_disabled' AS analysis_disabled,
       reports.report->'analysis'->'evidence'->'components' AS components,
       reports.report->'analysis'->>'runtime_provider' AS runtime_provider,
       receipts.report_id=reports.id AS current_report
FROM (SELECT t.report_id AS id,t.id AS receipt_id,(t.analysis->>'agent_id')::uuid AS agent_id,(t.analysis->>'run_id')::uuid AS run_id,(t.analysis->>'fence_generation')::bigint AS fence_generation,(t.analysis->>'contract_version')::integer AS contract_version,(t.analysis->>'policy_sha256')::text AS policy_sha256,(t.analysis->>'model_manifest_sha256')::text AS model_manifest_sha256,t.analysis->'report' AS report,(t.analysis->>'report_sha256')::text AS report_sha256,(t.analysis->>'created_at')::timestamptz AS created_at FROM library.receipts t WHERE t.kind='asset' AND t.analysis IS NOT NULL) reports
JOIN (SELECT * FROM library.receipts WHERE kind='asset') receipts ON receipts.id=reports.receipt_id
WHERE receipts.job_id=$1 ORDER BY reports.id LIMIT $2
