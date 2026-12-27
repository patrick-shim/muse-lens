SELECT states.post_id,posts.shortcode,states.job_state,states.carousel_complete,
       states.expected_assets,states.defer_stage,states.defer_reason,
       CASE WHEN states.job_state IN ('deferred_error','acquisition_skipped') THEN ARRAY(
         SELECT assets.slide_index FROM library.post_photos assets
         WHERE assets.post_id=states.post_id ORDER BY assets.slide_index LIMIT 10001
       ) ELSE '{}'::integer[] END AS source_ordinals,
       CASE WHEN states.job_state IN ('deferred_error','acquisition_skipped') THEN ARRAY(
         SELECT assets.slide_index FROM (SELECT * FROM library.receipts WHERE kind='asset') receipts
         JOIN library.post_photos assets ON assets.id=receipts.asset_id
         WHERE receipts.job_id=states.job_id AND assets.post_id=states.post_id
         ORDER BY assets.slide_index LIMIT 10001
       ) ELSE '{}'::integer[] END AS receipt_ordinals,
       CASE WHEN states.job_state IN ('deferred_error','acquisition_skipped') THEN ARRAY(
         SELECT assets.slide_index FROM (SELECT * FROM library.receipts WHERE kind='asset') receipts
         JOIN library.post_photos assets ON assets.id=receipts.asset_id
         WHERE receipts.job_id=states.job_id AND assets.post_id=states.post_id
           AND receipts.report_id IS NOT NULL
         ORDER BY assets.slide_index LIMIT 10001
       ) ELSE '{}'::integer[] END AS report_ordinals,
       CASE WHEN states.job_state IN ('deferred_error','acquisition_skipped') THEN ARRAY(
         SELECT assets.slide_index FROM (SELECT * FROM library.receipts WHERE kind='asset') receipts
         JOIN library.post_photos assets ON assets.id=receipts.asset_id
         WHERE receipts.job_id=states.job_id AND assets.post_id=states.post_id
           AND receipts.state IN('retained','filtered')
         ORDER BY assets.slide_index LIMIT 10001
       ) ELSE '{}'::integer[] END AS terminal_ordinals,
       (SELECT count(*) FROM library.post_photos assets WHERE assets.post_id=states.post_id) AS asset_count,
       (SELECT min(slide_index) FROM library.post_photos assets WHERE assets.post_id=states.post_id) AS first_slide,
       (SELECT max(slide_index) FROM library.post_photos assets WHERE assets.post_id=states.post_id) AS last_slide
FROM library.job_posts states
JOIN library.posts posts ON posts.id=states.post_id
WHERE states.job_id=$1 ORDER BY states.post_id LIMIT $2
