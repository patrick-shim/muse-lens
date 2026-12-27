SELECT jsonb_build_array(id,shortcode)
FROM library.posts WHERE profile_id=$1 ORDER BY id LIMIT $2
