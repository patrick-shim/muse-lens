// What the three lists of the cleanup share.
import { Icon, Photo, Skeleton, requestProblem } from 'muselens-ui';
import { photoPath } from '../gallery/data';
import { NotRead, useEnd } from '../base/reading';
import type { Pages } from './data';
import { say } from '../words/say';

export const Picture = ({ photo, alt, large = false }: { photo: number; alt: string; large?: boolean }) => (
  <Photo loading="lazy" decoding="async" src={photoPath(photo, large ? '/thumb/1600' : '/thumb/400')} alt={alt} />
);

/** Why the last move of one file did not happen, as one line below it. */
export function MoveProblem({ code }: { code: string | null | undefined }) {
  return code ? (
    <p className="cln-problem">
      <Icon name="triangle-alert" />
      {requestProblem(code).title}
    </p>
  ) : null;
}

/** The end of a list: it goes on by itself, waits, or says what is wrong. */
export function End<T>({ list, height = 80 }: { list: Pages<T>; height?: number }) {
  const { more, problem, rows, reading } = list;
  const end = useEnd(list, 600);
  return (
    <div ref={end}>
      <NotRead problem={problem} again={() => void list.again()} />
      {!problem && (!rows || (more && reading)) && <Skeleton label={say('Loading photos')} height={rows ? 80 : height} />}
    </div>
  );
}
