// Photos as every screen shows them. How large they are and what their corners are like is up to
// the place they stand in.
import { useState, type ButtonHTMLAttributes, type ImgHTMLAttributes, type ReactNode, type Ref } from 'react';
import { classes } from '../base/classes';
import { Icon, type IconName } from '../base/icons';
import { say } from '../words/say';

type PhotoProps = Omit<ImgHTMLAttributes<HTMLImageElement>, 'src'> & {
  /** Nothing while there is no picture yet. */
  src: string | undefined;
  /** All of the photo in its own shape, not a part that fills the place. */
  whole?: boolean;
  /** What stands there without a picture. */
  icon?: IconName;
  /** Said beside that drawing, where there is room for words. */
  none?: string;
};

/** A photo that fills its place, or a drawing there while it cannot be shown. */
export function Photo({ src, alt = '', whole = false, icon = 'images', none, className, ...props }: PhotoProps) {
  const [failed, setFailed] = useState<string>();
  if (!src || src === failed)
    return (
      <span className="sui-photo-none" {...(alt && !none ? { role: 'img', 'aria-label': say('A photo that cannot be shown') } : {})}>
        <Icon name={icon} />
        {none}
      </span>
    );
  return (
    <img
      {...props}
      className={classes('sui-photo', className)}
      data-whole={whole ? '' : undefined}
      src={src}
      alt={alt}
      onError={() => setFailed(src)}
    />
  );
}

/** A photo that is pressed. `label` says what for, and `children` lie over it. */
export function PhotoButton({
  src,
  label,
  lazy = false,
  children,
  className,
  ...props
}: Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'aria-label'> & { src: string | undefined; label: string; lazy?: boolean }) {
  return (
    <button type="button" aria-label={label} {...props} className={classes('sui-photo-button', className)}>
      <Photo src={src} {...(lazy ? { loading: 'lazy', decoding: 'async' } : {})} />
      {children}
    </button>
  );
}

/** Small photos in a row, of which one is shown large beside it. */
export function PhotoPicks<T extends string | number>({
  label,
  photos,
  current,
  onPick,
  className,
  ref,
}: {
  label: string;
  photos: readonly { id: T; src: string; label: string }[];
  current: T;
  onPick: (id: T) => void;
  className?: string;
  ref?: Ref<HTMLUListElement>;
}) {
  return (
    <ul ref={ref} className={classes('sui-picks', className)} aria-label={label}>
      {photos.map((photo) => (
        <li key={photo.id}>
          <PhotoButton
            lazy
            src={photo.src}
            label={photo.label}
            aria-current={photo.id === current ? 'true' : undefined}
            onClick={() => onPick(photo.id)}
          />
        </li>
      ))}
    </ul>
  );
}

/** Photos side by side to look through, each a `PhotoCard`. */
export function PhotoCards({ children }: { children: ReactNode }) {
  return <div className="sui-cards">{children}</div>;
}

/** One of them with a line below it. `out` is a photo that is not taken. */
export function PhotoCard({ src, out = false, onOpen, children }: { src: string; out?: boolean; onOpen: () => void; children: ReactNode }) {
  return (
    <figure className="sui-card" data-out={out ? '' : undefined}>
      <PhotoButton lazy src={src} label={say('Enlarge')} onClick={onOpen} />
      <figcaption>{children}</figcaption>
    </figure>
  );
}
