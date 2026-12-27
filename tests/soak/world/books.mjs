// Compares what is on the fake Instagram with what the server and its archive have. Whatever
// happened in between, at the end nothing is missing, nothing is there twice and nothing is changed.
import { createHash } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

/** What is wrong, in words. Empty when all is right. */
export async function check({ site, server }, accounts = [...site.accounts.keys()]) {
  const wrong = [];
  const say = (text) => wrong.push(text);
  const files = new Map();
  for (const entry of readdirSync(server.archive, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const path = join(entry.parentPath, entry.name).slice(server.archive.length + 1);
    if (path.startsWith('.instagram-tmp/')) say(`left in the temporary folder: ${path}`);
    else if (path !== '.instagram-archive-id') files.set(path, sha256(readFileSync(join(server.archive, path))));
  }
  const places = await server.rows(`SELECT l.relative_path AS path, p.sha256 FROM photo_locations l JOIN photos p ON p.id=l.file_id WHERE l.state='retained'`);
  const slides = await server.rows(`SELECT r.username AS account, o.shortcode AS code, s.slide_index AS slide, s.status, p.sha256, l.relative_path AS path, l.state
    FROM post_photos s JOIN posts o ON o.id=s.post_id JOIN profiles r ON r.id=o.profile_id
    LEFT JOIN photos p ON p.id=s.file_id LEFT JOIN photo_locations l ON l.id=s.location_id`);

  const known = new Map(places.map(({ path, sha256 }) => [path, sha256]));
  for (const [path, sum] of files) if (known.get(path) !== sum) say(known.has(path) ? `other bytes than in the books: ${path}` : `not in the books: ${path}`);
  for (const path of known.keys()) if (!files.has(path)) say(`in the books, not in the archive: ${path}`);
  const sums = [...files.values()];
  if (new Set(sums).size !== sums.length) say('a photo is in the archive twice');

  const booked = new Map(slides.map((row) => [`${row.account}/${row.code}/${row.slide}`, row]));
  let photos = 0;
  for (const account of accounts)
    for (const post of site.accounts.get(account))
      post.photos.forEach(({ id, kind }, i) => {
        const key = `${account}/${post.code}/${i + 1}`;
        const row = booked.get(key);
        const inside = sums.includes(sha256(site.photo(id)));
        // One that may show a person is kept. Only one that surely shows none is left out.
        if (kind === 'none') { if (inside) say(`shows nobody, but was kept: ${key}`); if (!row) say(`never looked at: ${key}`); }
        else if (!inside) say(`missing: ${key} (${row ? row.status : 'unknown to the server'})`);
        else if (!row?.path || !files.has(row.path)) say(`kept, but its post does not know it: ${key}`);
        else photos++;
      });
  return { wrong, photos, files: files.size };
}
