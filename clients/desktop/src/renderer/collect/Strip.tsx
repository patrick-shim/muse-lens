import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Avatar, Button, Icon, IconButton, Panel, ProgressBar, count, profileLabel, shortDate } from '../../../../../ui/src';
import { changing, collectedNow, holding } from '../../shared/presentation';
import type { AppView, Choice, Run } from '../../shared/view';
import { ask } from '../parts/bridge';

const labelOf = (choice?: Choice) => choice?.folder ?? choice?.name ?? '';
const STATE: Partial<Record<Run['state'], string>> = { working: '받는 중', waiting: '쉬는 중', paused: '일시정지', needs_you: '확인 필요' };

function dayOf(choice: Choice): string {
  const day = shortDate(new Date(choice.lastCheck!));
  // More than that has no room for an earlier day.
  return /^\D/.test(day) && choice.last && shortDate(new Date(choice.last.at)) === day ? `${day} ${count(choice.last.saved)}장` : day;
}

function waiting(choice: Choice): string {
  const { reached } = choice;
  if (choice.stopped) {
    if (!reached?.total) return '이어서 받기';
    const words = `${count(reached.done)}/${count(reached.total)}`;
    // Never cut: more digits than there is room for are told as a share.
    return words.length > 11 ? `${Math.floor((Math.min(reached.done, reached.total) / reached.total) * 100)}% 받음` : words;
  }
  return choice.photos ? `${count(choice.photos)}장` : '처음 받기';
}

/** Not the name of an account. */
const SEARCH = ' search';

/** One row of profiles, that is turned with its arrows or the wheel. */
function Row({ title, all, tone, children }: { title: string; all: number; tone: 'done' | 'left'; children: ReactNode }) {
  const row = useRef<HTMLUListElement>(null);
  const [more, setMore] = useState('');
  useEffect(() => {
    const element = row.current;
    if (!element) return;
    const look = () => {
      const left = element.scrollLeft > 4;
      const right = element.scrollLeft + element.clientWidth < element.scrollWidth - 4;
      setMore([left && 'left', right && 'right'].filter(Boolean).join(' '));
    };
    // A wheel that only turns up and down moves the row, too.
    const turn = (event: WheelEvent) => {
      if (element.scrollWidth <= element.clientWidth || Math.abs(event.deltaX) >= Math.abs(event.deltaY)) return;
      event.preventDefault();
      element.scrollBy({ left: event.deltaY, behavior: 'instant' });
    };
    const watch = new ResizeObserver(look);
    watch.observe(element);
    element.addEventListener('scroll', look);
    element.addEventListener('wheel', turn, { passive: false });
    look();
    return () => {
      watch.disconnect();
      element.removeEventListener('scroll', look);
      element.removeEventListener('wheel', turn);
    };
  }, [all]);
  const page = (way: number) => row.current?.scrollBy({ left: way * row.current.clientWidth });
  return (
    <section data-tone={tone}>
      <h3>
        {title} <small>{count(all)}개</small>
      </h3>
      <IconButton icon="chevron-left" label={`${title} 앞쪽`} disabled={!more.includes('left')} onClick={() => page(-1)} />
      <ul ref={row} aria-label={title}>
        {children}
      </ul>
      <IconButton icon="chevron-right" label={`${title} 뒤쪽`} disabled={!more.includes('right')} onClick={() => page(1)} />
    </section>
  );
}

/**
 * What is received now, and in two rows the profiles that are done and those that are left. Another
 * one is taken up after a question, as the present work then stops. `told`: the row of the computers
 * says what is received now, so it is not said twice.
 */
export function Strip({ view, told, onProfiles }: { view: AppView; told: boolean; onProfiles: () => void }) {
  const { run, engine } = view;
  const [asked, setAsked] = useState<Choice>();
  const [looked, setLooked] = useState<string>();
  /** The owner wants to see all of them, though only some are collected from. */
  const [everyone, setEveryone] = useState(false);
  /** What has the focus again after a question or a search: a profile by its name, or the search. */
  const back = useRef<string>(undefined);
  useEffect(() => {
    back.current = undefined;
  });
  const begun = STATE[run.state] !== undefined;
  const present = (begun && run.profile) || engine.selected;
  const names = engine.choices.filter((c) => c.name);
  // A profile that was switched off or taken out meanwhile is no choice any more, but its work is still shown.
  const gone = begun && run.profile ? { name: run.profile, ...(run.folder ? { folder: run.folder } : {}) } : undefined;
  const current: Choice | undefined = names.find((c) => c.name === present) ?? gone;
  const part = (looked ?? '').trim().toLowerCase();
  const { chosen } = engine;
  // A search is for any of them.
  const some = chosen && !everyone && !part;
  const { chosen: _, ...rest } = engine;
  const now = collectedNow({ ...view, engine: some ? engine : rest });
  const fits = (c: Choice) => !(begun && c.name === current?.name) && `${c.name} ${c.folder ?? ''}`.toLowerCase().includes(part);
  const done = now.done.filter(fits);
  const left = now.left.filter(fits);
  const kind = chosen ? `선택 수집 ${count(chosen.at)}/${count(chosen.all)}` : engine.selected === '' || engine.inTurn !== undefined ? '전체 수집' : '한 프로필 수집';
  const locked = engine.switching || run.step === 'stop' ? '하던 일을 옮겨 두고 있습니다.' : undefined;
  // Work goes on here, or rests. Changing it is asked first.
  const holds = holding(run);
  const leave = () => {
    back.current = asked?.name;
    setAsked(undefined);
  };
  const pick = (choice: Choice) => {
    if (holds) setAsked(choice);
    else ask({ type: 'select-profile', name: choice.name });
  };
  if (asked && !locked && holds)
    return (
      <Panel className="strip">
        <div className="strip-ask" onKeyDown={(event) => event.key === 'Escape' && leave()}>
          <Avatar name={asked.name} letter={asked.folder} {...(asked.face ? { src: asked.face } : {})} size={46} />
          <p role="alert">
            <b>이제 {labelOf(asked)} 프로필을 받을까요?</b> <span>{changing(run)}</span>
          </p>
          <Button autoFocus onClick={leave}>그대로 두기</Button>
          <Button
            tone="primary"
            onClick={() => {
              setAsked(undefined);
              ask({ type: 'switch-profile', name: asked.name });
            }}
          >
            바꾸기
          </Button>
        </div>
      </Panel>
    );
  const item = (c: Choice, words: string) => {
    const on = c === current;
    const share = c.stopped && c.reached?.total ? Math.min(100, (c.reached.done / c.reached.total) * 100) : undefined;
    return (
      <li key={c.name}>
        <button autoFocus={back.current === c.name} data-on={on ? '' : undefined} aria-current={on ? 'true' : undefined} disabled={!on && !!locked} title={on ? undefined : (locked ?? `${profileLabel(c.name, c.folder)} ${c.stopped ? '이어서 받기' : '받기'}`)} onClick={() => on || pick(c)}>
          <span className="strip-face" data-stopped={c.stopped ? '' : undefined} style={share === undefined ? undefined : { ['--share' as string]: `${share}%` }}>
            <Avatar name={c.name} letter={c.folder} {...(c.face ? { src: c.face } : {})} size={c.stopped ? 26 : 32} />
          </span>
          <span>
            <b>{labelOf(c)}</b>
            <small>{words}</small>
          </span>
        </button>
      </li>
    );
  };
  const { postsDone, postsTotal } = run;
  const nobody = <li className="strip-none">{part ? '찾는 이름이 없습니다' : '없습니다'}</li>;
  return (
    <Panel className="strip">
      {!told && (
        <div className="strip-now">
          {current ? (
            <Avatar name={current.name} letter={current.folder} {...(current.face ? { src: current.face } : {})} size={60} />
          ) : (
            <span className="everyone" aria-hidden="true">
              <Icon name="users" />
            </span>
          )}
          <div>
            <small className="strip-kind">{kind}</small>
            <b>{current ? labelOf(current) : '켜 둔 프로필 모두'}</b>
            <small>
              {STATE[run.state] ?? '고른 프로필'}
              {begun && postsTotal ? ` · ${Math.floor((Math.min(postsDone, postsTotal) / postsTotal) * 100)}%` : ''}
            </small>
            {begun && (
              <>
                <ProgressBar still={run.state !== 'working'} label="지금 받는 프로필의 진행" {...(postsTotal ? { value: postsDone, max: postsTotal } : { value: 0 })} />
                <small>{postsTotal ? `포스트 ${count(postsDone)} / ${count(postsTotal)}` : '포스트를 세는 중'}</small>
              </>
            )}
            {!begun && current && <small>{current.lastCheck !== undefined && !current.stopped ? dayOf(current) : waiting(current)}</small>}
            {!begun && !current && <small>{count(names.length)}개</small>}
          </div>
        </div>
      )}
      <div className="strip-rows">
        <Row title="받은 프로필" all={done.length} tone="done">
          {done.length ? done.map((c) => item(c, some && chosen.missed.includes(c.name) ? '건너뜀' : c.lastCheck === undefined ? '끝남' : dayOf(c))) : nobody}
        </Row>
        <Row title="받을 프로필" all={left.length} tone="left">
          {left.length ? left.map((c) => item(c, waiting(c))) : nobody}
        </Row>
      </div>
      <div className="strip-do">
        {looked === undefined ? (
          <button autoFocus={back.current === SEARCH} aria-label="프로필 찾기" onClick={() => setLooked('')}>
            <Icon name="search" /> <span>프로필 찾기</span>
          </button>
        ) : (
          <input
            type="search"
            autoFocus
            value={looked}
            placeholder="프로필 찾기"
            aria-label="프로필 찾기"
            onChange={(event) => setLooked(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== 'Escape') return;
              back.current = SEARCH;
              setLooked(undefined);
            }}
            onBlur={() => part || setLooked(undefined)}
          />
        )}
        {chosen && (
          <button aria-label={everyone ? '고른 프로필만 보기' : '모든 프로필 보기'} onClick={() => setEveryone(!everyone)}>
            <Icon name={everyone ? 'check' : 'users'} /> <span>{everyone ? '고른 것만 보기' : '모두 보기'}</span>
          </button>
        )}
        {!begun && present !== '' && (
          <button aria-label="모두 고르기" onClick={() => ask({ type: 'all-profiles' })}>
            <Icon name="users" /> <span>모두 고르기</span>
          </button>
        )}
        <button aria-label="프로필 추가" onClick={onProfiles}>
          <Icon name="plus" /> <span>프로필 추가</span>
        </button>
      </div>
    </Panel>
  );
}
