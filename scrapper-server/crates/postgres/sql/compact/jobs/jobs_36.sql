SELECT count(*)
FROM library.job_posts states
WHERE states.job_id = $1
  AND states.job_state NOT IN ('ownership_skipped','acquisition_skipped')
  AND (
      states.membership_state <> 'verified'
      OR states.job_state = 'discovered'
      OR (
          states.job_state IN ('actionable', 'accepted')
          AND states.date_action = 'process'
          AND (
              states.carousel_complete = FALSE
              OR states.expected_assets IS NULL
              OR states.expected_assets <> (
                  SELECT count(*)
                  FROM library.post_photos counted
                  WHERE counted.post_id = states.post_id
                    AND NOT EXISTS (
                        SELECT 1
                        FROM (SELECT asset_id AS superseded_asset_id FROM library.events WHERE event_type='corrected_slide') correction
                        WHERE correction.superseded_asset_id = counted.id
                    )
              )
              OR EXISTS (
                  SELECT 1
                  FROM library.post_photos assets
                  LEFT JOIN (SELECT * FROM library.receipts WHERE kind='asset') receipts
                    ON receipts.job_id = states.job_id
                   AND receipts.asset_id = assets.id
                  WHERE assets.post_id = states.post_id
                    AND NOT EXISTS (
                        SELECT 1
                        FROM (SELECT asset_id AS superseded_asset_id FROM library.events WHERE event_type='corrected_slide') correction
                        WHERE correction.superseded_asset_id = assets.id
                    )
                    AND (
                        assets.slide_index < 1
                        OR assets.slide_index > states.expected_assets
                        OR (assets.kind = 'video' AND assets.status <> 'skipped_video')
                        OR (
                            assets.kind = 'photo'
                            AND NOT (
                                CASE WHEN receipts.id IS NOT NULL
                                    THEN receipts.state IN (
                                        'verifying_existing', 'publishing', 'retained', 'filtered'
                                    )
                                    ELSE assets.status IN ('saved', 'filtered')
                                END
                            )
                        )
                        OR assets.kind NOT IN ('photo', 'video')
                    )
              )
          )
      )
      OR states.job_state NOT IN (
          'actionable', 'accepted', 'outside_window', 'deferred_limit',
          'history_terminal'
      )
  )

