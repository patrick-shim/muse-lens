// The photos of the stand-in server: drawn people with invented names and captions.
import { person, thing } from '../../../ui/gallery/art.ts';

const HAIR = ['ash blonde long hair', 'chestnut long wavy hair', 'a chestnut bob haircut', 'burgundy long hair'];
const WEAR = ['a yellow summer dress', 'a blue denim jacket', 'a red knit sweater', 'an olive trench coat', 'a teal silk blouse'];
const WHERE = ['against a coral wall, hard diagonal shadow', 'on a city street at night, bokeh lights', 'by a window, soft light'];
const SHAPES = [[1440, 1800], [1440, 1440], [1080, 1920], [1920, 1280], [1440, 1920], [undefined, undefined]];
const FOLDERS = [
  { folder: '데모 하루', usernames: ['demo_haru'] },
  { folder: '데모 민서', usernames: ['demo_minseo', 'demo_minseo.daily'] },
  { folder: '데모 지우', usernames: [] },
];
const DAY = 86_400_000;
const svg = (uri) => decodeURIComponent(uri.slice(uri.indexOf(',') + 1));

export class Gallery {
  #captions = 0;
  /** Photos that nobody can draw. */
  broken = new Set();
  constructor(count = 349) {
    this.photos = Array.from({ length: count }, (_, i) => {
      const id = count - i;
      const { folder, usernames } = FOLDERS[i % 3 === 2 ? 2 : i % 2];
      const [width, height] = SHAPES[(i * 7) % SHAPES.length];
      const words = `woman with ${HAIR[i % 4]}, wearing ${WEAR[i % 5]}, ${WHERE[i % 3]}`;
      return {
        id, folder, width, height, days: Math.floor(i / 40), username: usernames[0], thing: i % 23 === 7,
        files: [{ place: id * 10, folder, name: `demo_${id}_01.jpg`, moving: false }],
        captions: i % 23 === 7 ? [] : [this.write(words, 'model', i)], offered: undefined, request: undefined,
      };
    });
    const [, second] = this.photos;
    second.captions.push(this.write('an older text of the owner', 'owner', 9000), this.write('old', 'import', 90000));
    const [, , , third, fourth] = this.photos;
    // The second of them is the first as somebody edited it. The first was posted twice.
    third.edited = [{ id: fourth.id, original: false }];
    fourth.edited = [{ id: third.id, original: true }];
    third.twice = true;
    // Nobody could write a caption for this one, and on the next one is nobody.
    this.photos[7].unwritten = { reason: 'format_long', tries: 3 };
    this.photos[30].unwritten = { reason: 'no_person', tries: 0 };
    second.offered = this.write(`close-up portrait of a ${second.captions[0].text}, looking down, relaxed pose`, 'model', 1);
  }
  write(text, by, minutes = 0) {
    const model = by === 'model' ? { model: 'demo-vision' } : {};
    return { id: ++this.#captions, text, by, ...model, at: new Date(Date.now() - minutes * 60_000).toISOString() };
  }
  #post(photo) {
    const day = new Date(Date.now() - photo.days * DAY - DAY).toISOString().slice(0, 10);
    return photo.username && { username: photo.username, posted_on: day, slide: 1 + (photo.id % 4), url: `https://posts.invalid/${photo.id}/` };
  }
  #detail(photo) {
    const [caption, ...earlier] = photo.captions;
    const post = this.#post(photo);
    return {
      id: photo.id, width: photo.width, height: photo.height, bytes: 1_234_567,
      places: photo.files.filter((file) => !file.trashed), in_trash: photo.files.some((file) => file.trashed), posts: post ? [post, ...(photo.twice ? [{ ...post, slide: 9, url: `${post.url}again/` }] : [])] : [],
      edited: photo.edited, unwritten: photo.captions.length ? undefined : photo.unwritten,
      caption, offered: photo.offered, earlier, request: photo.request,
      added_at: new Date(Date.now() - photo.days * DAY).toISOString(),
    };
  }
  #list(view) {
    const within = { today: 1, week: 7, month: 30 }[view];
    return this.photos.filter((photo) => {
      if (photo.files.every((file) => file.trashed)) return false;
      if (view === 'without_caption') return !photo.captions.length;
      if (view === 'corrected') return photo.captions[0]?.by === 'owner';
      if (view === 'removed' || view === 'added') return false;
      return !within || photo.days < within;
    });
  }
  read(path, query) {
    const [, , , , id, , size] = path.split('/');
    if (path === '/web/v1/photos/counts')
      return {
        body: Object.fromEntries(
          ['today', 'week', 'month', 'all', 'without_caption', 'corrected', 'added', 'removed'].map((view) => [view, this.#list(view).length]),
        ),
      };
    if (path === '/web/v1/photos/folders')
      return { body: { folders: FOLDERS.map((one) => ({ ...one, photos: this.photos.filter((p) => p.folder === one.folder).length })) } };
    if (path === '/web/v1/photos') {
      const words = (query.get('q') ?? '').toLowerCase().split(/\s+/);
      const folder = query.get('folder');
      const found = this.#list(query.get('view') ?? 'all').filter(
        (photo) =>
          (folder === null || photo.folder === folder) &&
          words.every((word) => !word || photo.captions[0]?.text.toLowerCase().includes(word)),
      );
      const from = Number(query.get('cursor') ?? 0);
      return {
        body: {
          photos: found.slice(from, from + 60).map((photo) => ({
            id: photo.id, width: photo.width, height: photo.height, folder: photo.folder,
            username: photo.username, posted_on: this.#post(photo)?.posted_on, caption: photo.captions[0]?.text,
          })),
          next_cursor: from + 60 < found.length ? String(from + 60) : undefined,
        },
      };
    }
    const photo = this.photos.find((one) => one.id === Number(id));
    if (!photo) return { status: 404, body: { code: 'not_found', message: '', retryable: false } };
    if (!size && !path.endsWith('/original')) return { body: this.#detail(photo) };
    if (this.broken.has(photo.id)) return { status: 404, body: { code: 'photo_unreadable', message: '', retryable: false } };
    return { type: 'image/svg+xml', body: svg(photo.thing ? thing() : person(photo.id)) };
  }
  change(what, body) {
    if (what.endsWith('/captions/length')) {
      const words = body.text.split(/\s+/).filter(Boolean).length;
      return { status: 200, body: { most: 65, ...(/^[\x20-\x7e\s]*$/.test(body.text) && { tokens: words }) } };
    }
    const [, id, step = ''] = what.match(/photos\/(\d+)\/caption(\/.*)?$/);
    const photo = this.photos.find((one) => one.id === Number(id));
    const refused = () => ({
      status: 409,
      body: { code: 'caption_changed', message: '', retryable: false, photo: this.#detail(photo) },
    });
    if (step === '/job') photo.request ??= 'waiting';
    else if (step === '/job/cancel') photo.request = undefined;
    else {
      if ((body.shown ?? undefined) !== photo.captions[0]?.id) return refused();
      if (step === '') photo.captions.unshift(this.write(body.text, 'owner'));
      else {
        const every = photo.offered ? [...photo.captions, photo.offered] : photo.captions;
        const wanted = every.find((caption) => caption.id === body.caption);
        photo.captions = [wanted, ...every.filter((caption) => caption !== wanted)];
        photo.offered = undefined;
      }
    }
    return { status: 200, body: this.#detail(photo) };
  }
}
