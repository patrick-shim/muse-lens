import { useEffect, useState } from 'react';
import { Button, Dialog, DragLine, Empty, Notice, PageHead, Panel, ProgressBar, Segmented, Stat, Tag, count } from '../../../../ui/src';
import { TRIALS } from '../../../../server/generated/situations';
import { compare, keeping, saves, stopAt, stops } from '../shared/line';
import type { ChoiceView, Judgement, TrialView } from '../shared/view';
import { ask, bridge } from './bridge';

/** Photos shown on each side of the line until more are asked for. The line itself stays in sight. */
const ABOVE = 8;
const BELOW = 24;
const SIZES = [
  { value: '500', label: '500장' },
  { value: '1000', label: '1,000장' },
  { value: '3000', label: '3,000장' },
] as const;

/** Where the line for doubtful photos stands, drawn between photos of the owner. */
export function PhotoLine({ choice: { choice, line, busy }, trial, onBack }: { choice: ChoiceView; trial: TrialView | undefined; onBack: () => void }) {
  const [size, setSize] = useState<(typeof SIZES)[number]['value']>('500');
  const [photos, setPhotos] = useState<readonly Judgement[]>([]);
  const [chosen, setChosen] = useState<number>();
  const [above, setAbove] = useState(ABOVE);
  const [below, setBelow] = useState(BELOW);
  const [large, setLarge] = useState<string>();
  const { state, judged = 0, skipped = 0, all, why, stopped } = trial ?? {};
  useEffect(() => {
    let live = true;
    void bridge()
      .trial()
      .then((found) => live && setPhotos(found));
    return () => {
      live = false;
    };
  }, [judged, state]);
  const looking = state === 'looking';
  const places = stops(photos, line.person, line.now);
  const at = stopAt(places, chosen ?? line.now);
  const next = places[at]!;
  const { lower } = next;
  const { now, added, dropped } = compare(photos, line.now, lower);
  const begin = () => {
    setChosen(undefined);
    ask({ type: 'photo-trial', count: Number(size) });
  };
  const apply = () => {
    // The strictest line is the other choice: only photos that certainly show a person.
    ask(at === 0 ? { type: 'photo-choice', choice: 'person' } : { type: 'photo-choice', choice: 'any_trace', from: lower });
    setChosen(undefined);
  };
  const start = Math.max(0, next.kept - above);
  const grid = (from: number, to: number) => (
    <div className="line-photos">
      {photos.slice(from, to).map(({ src, score }) => (
        <figure key={src} data-out={saves(score, lower) ? undefined : ''}>
          <button aria-label="크게 보기" onClick={() => setLarge(src)}>
            <img src={src} alt="" loading="lazy" />
          </button>
          <figcaption>
            {!saves(score, lower) ? <Tag>받지 않음</Tag> : score >= line.person ? <Tag tone="ok">사람</Tag> : <Tag tone="warn">애매함</Tag>}
            <Button tone="quiet" onClick={() => setChosen(keeping(score, line.person))}>
              여기까지
            </Button>
          </figcaption>
        </figure>
      ))}
    </div>
  );
  const tools = (
    <>
      <Segmented label="살펴볼 사진 수" value={size} onChange={setSize} options={SIZES} />
      <Button {...(photos.length ? {} : { tone: 'primary' as const })} icon="scan-search" onClick={begin}>
        {photos.length ? '다시 살펴보기' : '살펴보기'}
      </Button>
    </>
  );
  const problem = why === undefined ? undefined : (TRIALS[why] ?? TRIALS.failed);
  return (
    <main className="settings-page line-page">
      <PageHead
        title="애매한 사진은 어디까지 받을까요?"
        lead="서버에 저장된 사진 일부를 이 컴퓨터가 다시 살펴보고, 사람이 또렷한 것부터 차례로 보여 줍니다. 저장된 사진은 지우거나 바꾸지 않습니다."
        before={
          <Button tone="quiet" icon="chevron-left" onClick={onBack}>
            설정
          </Button>
        }
      >
        {photos.length > 0 && !looking && tools}
      </PageHead>
      {looking ? (
        <Panel>
          <ProgressBar label="사진을 살펴보는 중" value={all === undefined ? undefined : judged + skipped} max={all || 1} />
          <div className="line-tools">
            <span className="sui-muted" role="status">
              {all === undefined ? '서버에서 사진을 고르고 있습니다.' : `${count(all)}장 중 ${count(judged + skipped)}장을 살펴봤습니다. 끝나기 전에도 선을 옮겨 볼 수 있습니다.`}
            </span>
            <Button icon="square" onClick={() => ask({ type: 'photo-trial-stop' })}>
              그만 살펴보기
            </Button>
          </div>
        </Panel>
      ) : (
        photos.length === 0 && (
          <Panel>
            <div className="line-tools">{tools}</div>
            <p className="sui-small sui-muted">몇 분 걸릴 수 있고, 그동안 사진을 받는 일은 멈추지 않습니다.</p>
          </Panel>
        )
      )}
      {problem && (
        <Notice tone={problem.tone === 'ok' ? 'warn' : problem.tone} title={problem.title}>
          {problem.doing} {problem.youCan}
        </Notice>
      )}
      {photos.length === 0 ? (
        state === 'ended' &&
        !problem &&
        !stopped && (
          <Empty icon="images" title="살펴볼 사진이 없습니다">
            <p>서버에 저장된 사진이 생기면 다시 해 주세요.</p>
          </Empty>
        )
      ) : (
        <>
          <Panel className="line-choice" aria-busy={busy}>
            <DragLine
              label="받을 사진의 선"
              value={at}
              min={0}
              max={Math.max(1, places.length - 1)}
              text={(index) => `${count(places[Math.min(index, places.length - 1)]!.kept)}장 받음`}
              onChange={(index) => setChosen(places[Math.min(index, places.length - 1)]!.lower)}
            />
            <div className="choice-scale sui-small sui-muted">
              <span>분명한 사람만</span>
              <span>조금이라도 보이면 모두</span>
            </div>
            <div className="line-counts">
              <Stat value={`${count(now)}장`} label="지금 기준으로 받는 사진" />
              <Stat value={dropped ? `−${count(dropped)}장` : `+${count(added)}장`} label={dropped ? '이 선이면 덜 받음' : '이 선이면 더 받음'} />
              <Stat value={`${count(photos.length - now - added + dropped)}장`} label="이 선이면 받지 않음" />
              <Button tone="primary" icon="check" disabled={busy || lower === line.now || (at === 0 && choice === 'person')} onClick={apply}>
                {busy ? '바꾸는 중' : '이 선으로 바꾸기'}
              </Button>
            </div>
          </Panel>
          <p className="line-notes sui-small sui-muted">
            바꾸면 다음에 시작하는 수집부터, 모든 컴퓨터에 적용됩니다. 선을 고르기 쉽도록 애매한 사진을 더 많이 섞었고, 최근 받을 때 버린 사진도 함께 보입니다.
            {skipped > 0 && ` 없어졌거나 열리지 않은 사진 ${count(skipped)}장은 뺐습니다.`}
          </p>
          {start > 0 && <Button onClick={() => setAbove(above + BELOW)}>더 또렷한 사진 보기</Button>}
          {grid(start, next.kept)}
          <div className="line-here" role="separator">
            여기가 선입니다. 아래 사진은 받지 않습니다
          </div>
          {grid(next.kept, next.kept + below)}
          {next.kept + below < photos.length && <Button onClick={() => setBelow(below + BELOW)}>더 흐린 사진 보기</Button>}
        </>
      )}
      <Dialog open={large !== undefined} title="사진" onClose={() => setLarge(undefined)}>
        {large && <img className="line-large" src={large} alt="크게 본 사진" />}
      </Dialog>
    </main>
  );
}
