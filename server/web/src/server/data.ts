// What was changed on the server, newest first.
import { useEffect, useState } from 'react';
import { isProblem, useSpaced, type Problem } from 'muselens-ui';
import type { Audit } from '../../../generated/web-v1';
import { get } from '../base/api';

export function useChanges() {
  const [audit, setAudit] = useState<Audit>();
  const [problem, setProblem] = useState<Problem>();
  const read = useSpaced(async () => {
    try {
      setAudit(await get<Audit>('/web/v1/audit'));
      setProblem(undefined);
    } catch (error) {
      if (!isProblem(error)) throw error;
      setProblem(error);
    }
  });
  useEffect(() => read(true), [read]);
  return { events: audit?.events, problem, read: () => read(true) };
}
