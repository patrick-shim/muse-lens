import type { HealthPart, PartHealth, Problem } from '../../../server/generated/web-v1';
import { PARTS } from '../../../server/generated/situations';
import { Panel, Status } from './display';
import { ago, count } from '../words/format';
import { Icon, type IconName } from '../base/icons';
import { serverProblem } from '../words/words';

const ICONS: Record<HealthPart, IconName> = { server: 'server', database: 'database', archive: 'hard-drive', backup: 'shield-check', captions: 'sparkles' };

/** A clock that is wrong somewhere would tell of the future. */
const since = (at: string | null | undefined, now: Date) => (at && new Date(at) <= now ? ago(new Date(at), now) : undefined);

/** How each part of the server does, side by side. One that nobody can tell of is shown so. */
export function HealthPanel({ parts, now }: { parts: readonly PartHealth[]; now: Date }) {
  return (
    <ul className="sui-health" aria-label="서버의 상태">
      {(Object.keys(ICONS) as HealthPart[]).map((part) => {
        const known = parts.find((one) => one.part === part);
        const when = since(known?.at, now);
        return (
          <li key={part} data-tone={known?.tone}>
            <Icon name={ICONS[part]} />
            <Status tone={known?.tone ?? 'off'}>
              <b>{PARTS[part]}</b>
            </Status>
            <p>{known?.text ?? '지금은 알 수 없습니다'}</p>
            {when && <small>{when}</small>}
          </li>
        );
      })}
    </ul>
  );
}

/** What is wrong with the server or its work. */
export function ProblemPanel({ problems, now }: { problems: readonly Problem[]; now: Date }) {
  if (problems.length === 0) return null;
  return (
    <Panel title={`문제 ${count(problems.length)}건`}>
      <ul className="sui-problems" aria-label="문제">
        {problems.map((problem, index) => {
          const { title, text } = serverProblem(problem);
          const when = since(problem.at, now);
          return (
            <li key={index}>
              <div>
                <b>{title}</b>
                <span>{text}</span>
                {problem.files?.map((file) => <span key={file}>{file}</span>)}
              </div>
              {when && <small>{when}</small>}
            </li>
          );
        })}
      </ul>
    </Panel>
  );
}
