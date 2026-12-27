SELECT EXISTS(SELECT 1 FROM (SELECT p.id,p.profile_id,p.shortcode,p.status,p.carousel_complete::integer AS carousel_complete,p.expected_assets FROM library.posts p) posts
            JOIN (SELECT a.*,a.location_id AS catalog_file_instance_id FROM library.post_photos a) assets ON assets.post_id=posts.id
            WHERE posts.id=$1 AND posts.shortcode=$2 AND posts.carousel_complete=1
                AND posts.expected_assets=$3 AND assets.id=$4 AND assets.slide_index=1
                AND assets.stable_key=$5 AND assets.kind='photo' AND assets.status='saved'
                AND assets.catalog_file_instance_id=$6
                AND NOT EXISTS(SELECT 1 FROM (SELECT asset_id AS superseded_asset_id,(detail->>'canonical_asset_id')::bigint AS canonical_asset_id,(detail->>'correction_id')::uuid AS correction_id FROM library.events WHERE event_type='corrected_slide') items
                    WHERE items.superseded_asset_id=assets.id))
