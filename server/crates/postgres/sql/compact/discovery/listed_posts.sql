-- How many posts of profile $1 a list of one of its jobs showed.
SELECT count(*)
FROM library.posts posts
WHERE posts.profile_id = $1
  AND EXISTS (SELECT 1 FROM library.job_posts seen WHERE seen.post_id = posts.id)
