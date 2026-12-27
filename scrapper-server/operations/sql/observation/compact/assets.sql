SELECT jsonb_build_array(posts.id,posts.shortcode,assets.id,assets.slide_index,assets.kind,assets.stable_key)
FROM library.posts posts JOIN library.post_photos assets ON assets.post_id=posts.id
WHERE posts.profile_id=$1 ORDER BY posts.id,assets.slide_index,assets.id LIMIT $2
