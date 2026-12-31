// Captions that were begun and not saved, by photo. They wait for the owner to come back, also
// from signing in again, which loads the page anew. This browser tab keeps them, nothing else.
const place = (photo: number) => `gallery.draft.${photo}`;
/** The caption that counted when the owner began to write. */
const since = (photo: number) => `${place(photo)}.since`;

export const drafts = {
  get: (photo: number) => sessionStorage.getItem(place(photo)) ?? undefined,
  set: (photo: number, text: string) => sessionStorage.setItem(place(photo), text),
  delete: (photo: number) => {
    sessionStorage.removeItem(place(photo));
    sessionStorage.removeItem(since(photo));
  },
  /** Undefined until it is known. `null`: the photo had none. */
  since: (photo: number) => JSON.parse(sessionStorage.getItem(since(photo)) ?? '{}').caption as number | null | undefined,
  began: (photo: number, caption: number | null | undefined) => sessionStorage.setItem(since(photo), JSON.stringify({ caption })),
};
