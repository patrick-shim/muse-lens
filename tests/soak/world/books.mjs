// Compares what is on the fake Instagram with what the server and its archive have. Whatever
// happened in between, at the end nothing is missing, nothing is there twice and nothing is changed.
import { createHash } from 'node:crypto';

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

/** What is wrong, in words. Empty when all is right. */
export async function check({ site, server }, accounts = [...site.accounts.keys()]) {
  const wrong = [];
  const say = (text) => wrong.push(text);
  const files = new Map();
  const trash = new Map();
  for (const [path, sum] of await server.files()) {
    if (path.startsWith('.instagram-tmp/')) server.wasCut || say(`left in the temporary folder: ${path}`);
    else if (path.startsWith('.muselens-trash/')) trash.set(path, sum);
    else if (path === '.muselens-server') continue; // The mark of the server that keeps this folder.
    else if (path !== '.instagram-archive-id') files.set(path, sum);
  }
  const places = await server.rows(`SELECT l.relative_path AS path, p.sha256 FROM photo_locations l JOIN photos p ON p.id=l.file_id WHERE l.state='retained'`);
  const slides = await server.rows(`SELECT r.username AS account, o.shortcode AS code, s.slide_index AS slide, s.status, p.sha256
    FROM post_photos s JOIN posts o ON o.id=s.post_id JOIN profiles r ON r.id=o.profile_id
    LEFT JOIN photos p ON p.id=s.file_id`);

  const thrown = await server.rows(`SELECT l.relative_path AS path, p.sha256 FROM photo_locations l JOIN photos p ON p.id=l.file_id WHERE l.state='trashed'`);
  const inTrash = new Map(thrown.map(({ path, sha256 }) => [path, sha256]));
  for (const [path, sum] of trash) if (inTrash.get(path) !== sum) say(`not in the books of the trash: ${path}`);
  for (const path of inTrash.keys()) if (!trash.has(path)) say(`in the books of the trash, not there: ${path}`);

  const known = new Map(places.map(({ path, sha256 }) => [path, sha256]));
  for (const [path, sum] of files) if (known.get(path) !== sum) say(known.has(path) ? `other bytes than in the books: ${path}` : `not in the books: ${path}`);
  for (const path of known.keys()) if (!files.has(path)) say(`in the books, not in the archive: ${path}`);
  const sums = [...files.values()];
  if (new Set(sums).size !== sums.length) say('a photo is in the archive twice');

  // The number of a slide is a name that it keeps. After a change of the post it is no place in it.
  const booked = Map.groupBy(slides, (row) => `${row.account}/${row.code}`);
  for (const [post, rows] of booked) {
    const known = rows.map((row) => row.sha256).filter(Boolean);
    if (new Set(known).size !== known.length) say(`the same photo is there twice in ${post}`);
  }
  let photos = 0;
  for (const account of accounts)
    for (const post of site.accounts.get(account))
      post.photos.forEach(({ id, kind }, i) => {
        const key = `${account}/${post.code}/${i + 1}`;
        const rows = booked.get(`${account}/${post.code}`) ?? [];
        if (kind === 'video') return void (rows.length < post.photos.length && say(`never looked at: ${key}`));
        // Which of them it is depends on what the page offered. Any of them, but only one for the post.
        const right = site.largest(id).map(sha256);
        const row = rows.find((each) => right.includes(each.sha256)) ?? rows.find((each) => each.slide === i + 1);
        const inside = right.some((sum) => sums.includes(sum));
        // One that may show a person is kept. Only one that surely shows none is left out.
        if (kind === 'none') { if (inside) say(`shows nobody, but was kept: ${key}`); if (rows.length < post.photos.length) say(`never looked at: ${key}`); }
        else if (!inside) say(`missing: ${key} (${row ? row.status : 'unknown to the server'})`);
        // The post knows the photo, and the photo knows its files, whichever of them stayed.
        else if (!right.includes(row?.sha256)) say(`kept, but its post does not know it: ${key}`);
        else if (rows.filter(({ sha256: sum }) => right.includes(sum)).length > 1) say(`kept in two sizes: ${key}`);
        else photos++;
      });
  return { wrong, photos, files: files.size };
}
