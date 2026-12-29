// Captions that were begun and not saved, by photo. They wait for the owner to come back, also
// from signing in again, which loads the page anew. This browser tab keeps them, nothing else.
const place = (photo: number) => `gallery.draft.${photo}`;

export const drafts = {
  get: (photo: number) => sessionStorage.getItem(place(photo)) ?? undefined,
  set: (photo: number, text: string) => sessionStorage.setItem(place(photo), text),
  delete: (photo: number) => sessionStorage.removeItem(place(photo)),
};
