// What the three lists of the cleanup share.
import { Icon, Photo, ProblemNotice, Skeleton, requestProblem, type Problem } from 'muselens-ui';
import { photoPath } from '../gallery/data';
import { NotRead, useEnd } from '../reading';
import type { Pages } from './data';

export const Picture = ({ photo, alt, large = false }: { photo: number; alt: string; large?: boolean }) => (
  <Photo loading="lazy" decoding="async" src={photoPath(photo, large ? '/thumb/1600' : '/thumb/400')} alt={alt} />
);

/** Why something was refused, in the words of the server. */
export function Refused({ problem }: { problem: Problem | undefined }) {
  const words = problem && requestProblem(problem.code);
  return words && <ProblemNotice tone="warn" words={words} />;
}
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
      {!problem && (!rows || (more && reading)) && <Skeleton label="사진을 불러오는 중" height={rows ? 80 : height} />}
    </div>
  );
}
