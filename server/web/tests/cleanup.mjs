// The cleanup of the stand-in server, over the drawn photos of its gallery. As in the real
// one, files move a little later than the answer comes.
const refused = (code) => ({ status: 409, body: { code, message: '', retryable: false } });

export class Cleanup {
  #place = 90_000;
  #kept = new Set();
  /** How long a file is on its way. */
  delay = 300;
  /** The next file does not move, for this reason. */
  fails = undefined;
  constructor(gallery) {
    this.gallery = gallery;
    const photos = gallery.photos;
    for (const at of [0, 3, 9, 14, 20, 33])
      for (const [i, [folder, name]] of [['데모 하루/예전 모음', 'IMG_8841.jpg'], ['정리 전', '복사본 (2).jpg']].entries())
        if (i === 0 || at % 9 === 0) photos[at].files.push(this.#file(folder, name));
    this.similar = [[1, 5, 8], [2, 6], [10, 15]].map((group) => group.map((at) => photos[at]));
    const gone = { ...photos[40], id: 500, files: [this.#file('데모 지우', 'demo_500_01.jpg')] };
    photos.push(gone);
    this.#trash(gone, gone.files[0]);
    photos[41].files.push(this.#file('정리 전', 'IMG_0007.jpg'));
    this.#trash(photos[41], photos[41].files[1]);
  }
  #file(folder, name) {
    return { place: ++this.#place, folder, name, moving: false };
  }
  #trash(photo, file) {
    file.trashed = new Date().toISOString();
  }
  #here = (photo) => photo.files.filter((file) => !file.trashed);
  #move(file, after) {
    file.moving = true;
    file.problem = undefined;
    const fails = this.fails;
    this.fails = undefined;
    setTimeout(() => {
      file.moving = false;
      file.deleting = false;
      if (fails) file.problem = fails;
      else after(file);
    }, this.delay);
  }
  #page(all, query, name, extra = {}) {
    const [from, limit] = [Number(query.get('cursor') ?? 0), Number(query.get('limit') ?? 30)];
    return {
      [name]: all.slice(from, from + limit), total: all.length, ...extra,
      next_cursor: from + limit < all.length ? String(from + limit) : undefined,
    };
  }
  read(path, query) {
    const size = ({ width, height }) => ({ width, height, bytes: 1_234_567 });
    if (path.endsWith('/same')) {
      const several = this.gallery.photos.filter((photo) => this.#here(photo).length > 1 && !this.#kept.has(photo.id));
      const same = several.map((photo) => ({
        id: photo.id, ...size(photo), caption: photo.captions[0]?.text,
        copies: this.#here(photo).map((file) => ({
          ...file, standard_name: file.name.startsWith('demo_'), usernames: file.folder === photo.folder && photo.username ? [photo.username] : [],
        })),
      }));
      return this.#page(same, query, 'photos');
    }
    if (path.endsWith('/similar')) {
      const groups = this.similar.map((group) => ({
        photos: group.map((photo, i) => ({
          id: photo.id, width: 1440 - i * 360, height: 1800 - i * 450, bytes: 812_000 - i * 200_000,
          folder: photo.folder, name: photo.files[0].name, caption: photo.captions[0]?.text,
        })),
        more: 0,
      }));
      return this.#page(groups, query, 'groups');
    }
    const trash = this.gallery.photos.flatMap((photo) =>
      photo.files.filter((file) => file.trashed).map((file) => ({
        place: file.place, photo: photo.id, folder: file.folder, name: file.name, ...size(photo),
        trashed_at: file.trashed, only_here: this.#here(photo).length === 0, moving: file.moving && !file.deleting, problem: file.problem,
        deleting: file.deleting ?? false, comes_back: photo.id !== 500,
      })),
    );
    return this.#page(trash, query, 'photos', { bytes: trash.length * 1_234_567 });
  }
  change(path, body) {
    const done = (moving = 0) => ({ status: 200, body: { moving } });
    if (path.endsWith('/similar/dismiss')) {
      this.similar = this.similar.filter((group) => group.some((photo) => !body.photos.includes(photo.id)));
      return done();
    }
    if (path.endsWith('/restore')) {
      const file = this.gallery.photos.flatMap((photo) => photo.files).find((one) => one.place === body.place);
      this.#move(file, () => (file.trashed = undefined));
      return done(1);
    }
    if (path.endsWith('/trash/delete')) {
      const owners = body.places.map((place) => this.gallery.photos.find((photo) => photo.files.some((file) => file.place === place && file.trashed && !file.moving)));
      if (owners.includes(undefined) || body.files !== owners.length || body.bytes !== owners.length * 1_234_567) return refused('copies_changed');
      for (const [at, place] of body.places.entries()) {
        const file = owners[at].files.find((one) => one.place === place);
        file.deleting = true;
        this.#move(file, () => (owners[at].files = owners[at].files.filter((one) => one !== file)));
      }
      return done(body.places.length);
    }
    const photo = this.gallery.photos.find((one) => one.id === body.photo);
    const staying = this.#here(photo).filter((file) => !file.moving);
    if (path.endsWith('/keep-all')) {
      this.#kept.add(photo.id);
      return done();
    }
    const leaving = path.endsWith('/keep-one') ? body.trash : [body.place];
    if (leaving.some((place) => !staying.some((file) => file.place === place))) return refused('copies_changed');
    if (leaving.length === staying.length && !body.last) return refused('last_place');
    for (const file of staying) if (leaving.includes(file.place)) this.#move(file, () => this.#trash(photo, file));
    return done(leaving.length);
  }
}
