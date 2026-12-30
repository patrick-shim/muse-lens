// The server itself: how its parts do, where photos are kept, and who changed what.
import type { ReactNode } from 'react';
import { HealthPanel, Page, PageHead, ProblemPanel, Skeleton } from 'muselens-ui';
import type { Progress } from '../../../generated/web-v1';
import type { Place } from '../base/place';
import { SCREENS, viewOf } from '../frame/screens';
import { Views } from '../frame/views';
import { say } from '../words/say';
import { ChangesView } from './changes';
import { StorageView } from './storage';

export function ServerScreen({
  place,
  atHome,
  progress,
  version,
  maintenance,
  now,
}: {
  place: Place;
  atHome: boolean;
  progress: Progress | undefined;
  version: ReactNode;
  maintenance: ReactNode;
  now: Date;
}) {
  const view = viewOf('server', place.query, atHome);
  return (
    <Page>
      <PageHead title={SCREENS.server.label} lead={say('It keeps the records, saves the photos on the NAS and hands out the work.')} />
      <Views of="server" current={view} atHome={atHome} />
      {view === 'storage' ? (
        <StorageView now={now} />
      ) : view === 'changes' ? (
        <ChangesView now={now} />
      ) : progress ? (
        <>
          <HealthPanel parts={progress.health ?? []} now={now} />
          <ProblemPanel problems={progress.problems} now={now} />
          <div className="web-halves">
            {version}
            {maintenance}
          </div>
        </>
      ) : (
        <Skeleton height={240} />
      )}
    </Page>
  );
}
