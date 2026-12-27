/** The part's own class, and the caller's beside it. */
export const classes = (own: string, more?: string) => (more ? `${own} ${more}` : own);
