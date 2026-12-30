// The gallery: the photos of the archive, newest first. Open at home only.
import { useCallback, useEffect, useRef, useState } from 'react';
import {
  Button,
  ButtonLink,
  Dialog,
  Empty,
  Icon,
  Page,
  PageHead,
  Picker,
  Skeleton,
  Switch,
  TextField,
  count,
} from 'muselens-ui';
import type { GalleryView } from '../../../generated/web-v1';
import { NotRead, useEnd } from '../base/reading';
import { VIEWS, useFolders, useGallery, useShownCaptions } from './data';
import { Grid } from './grid';
import { usePlace } from './place';
import { Viewer } from './viewer';

const RECENT: readonly GalleryView[] = ['today', 'week', 'month'];
function Folders({
  folders,
  chosen,
  onPick,
}: {
  folders: ReturnType<typeof useFolders>;
  chosen: string | undefined;
  /** Without a folder it is all of them. */
  onPick: (folder: string | undefined) => void;
}) {
  if (!folders) return <Skeleton height={240} />;
  return (
    <Picker
      label="프로필"
      value={chosen === undefined ? 'all' : `folder ${chosen}`}
      items={[
        { id: 'all', label: '프로필 전체', group: true },
        ...folders.map((one) => ({
          id: `folder ${one.folder}`,
          label: folderName(one.folder, one.usernames),
          note: `${count(one.photos)}장`,
        })),
      ]}
      onPick={(id) => onPick(id === 'all' ? undefined : id.slice('folder '.length))}
    />
  );
}

export function GalleryScreen({ arrived }: { arrived: number | undefined }) {
  const { open, question, search, setSearch, editing, setEditing, ask, show, close } = usePlace();
  const [captions, setCaptions] = useShownCaptions();
  const [picking, setPicking] = useState(false);
  // Every photo of the list gets it, so it stays the same function.
  const latest = useRef(show);
  latest.current = show;
  const openPhoto = useCallback((id: number, edit?: boolean) => latest.current(id, edit), []);
  const folders = useFolders();
  const { list, counts, fresh: arrivedNow, showFresh, changed } = useGallery(question, open, arrived);
  const { photos, more, readMore, problem } = list;
  const at = photos?.findIndex((photo) => photo.id === open) ?? -1;
  const end = useEnd(list, 1200);
  // Looking through the photos one by one, the list goes on as well.
  useEffect(() => {
    if (at >= 0 && photos && at > photos.length - 10) readMore();
  });

  const folder = folders?.find((one) => one.folder === question.folder);
  const narrowed = question.folder !== undefined || question.words !== '';
  const total = !narrowed
    ? counts?.[question.view]
    : question.view === 'all' && !question.words
      ? folder?.photos
      : !more && photos
        ? photos.length
        : undefined;
  const who = question.folder === undefined ? undefined : folderName(question.folder, folder?.usernames);
  const title = `${[who, VIEWS[question.view].label].filter(Boolean).join(' · ')}${total === undefined ? '' : ` ${count(total)}장`}`;
  const fresh = narrowed ? 0 : arrivedNow;
  const chips = Object.entries(VIEWS) as [GalleryView, (typeof VIEWS)[GalleryView]][];

  return (
    <Page>
      <PageHead title={title} name={who}>
        <TextField
          label="캡션 찾기"
          hideLabel
          raised
          icon="search"
          type="search"
          placeholder="캡션에서 낱말 찾기"
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />
        <div className="gal-switch">
          <span aria-hidden="true">캡션 함께 보기</span>
          <Switch label="캡션 함께 보기" checked={captions} onChange={setCaptions} />
        </div>
      </PageHead>
      {/* The browser leaves one that is only cut where it is. */}
      <div className="gal-views" role="group" aria-label="보기" onFocus={({ target }) => target.scrollIntoView({ block: 'nearest', inline: 'nearest' })}>
        <button type="button" className="gal-folder" aria-haspopup="dialog" onClick={() => setPicking(true)}>
          <Icon name="users" />
          {who ?? '프로필 전체'}
          <Icon name="chevron-down" />
        </button>
        {chips.map(([view, { label }]) => (
          <button key={view} type="button" aria-pressed={view === question.view} onClick={() => ask({ view })}>
            {label}
            {counts && view !== 'all' && !RECENT.includes(view) && counts[view] > 0 && <span>{count(counts[view])}</span>}
          </button>
        ))}
      </div>
      {fresh > 0 && question.view !== 'removed' && (
        <button
          type="button"
          className="gal-fresh"
          onClick={() => {
            showFresh();
            scrollTo(0, 0);
          }}
        >
          <Icon name="refresh-cw" />새 사진 {count(fresh)}장 보기
        </button>
      )}
      {photos && photos.length > 0 && <Grid photos={photos} captions={captions} onOpen={openPhoto} />}
      {photos?.length === 0 && (
        <Empty icon="images" title={narrowed ? '찾는 사진이 없습니다' : VIEWS[question.view].none}>
          {question.view !== 'all' ? (
            <Button onClick={() => ask({ view: 'all' })}>전체에서 보기</Button>
          ) : narrowed ? (
            <Button
              onClick={() => {
                setSearch('');
                ask({ folder: undefined, words: '' });
              }}
            >
              모든 사진 보기
            </Button>
          ) : (
            <>
              <p>연결한 컴퓨터의 앱에서 사진을 받으면 여기에 보입니다.</p>
              <ButtonLink href="/app/computers">컴퓨터 보기</ButtonLink>
            </>
          )}
        </Empty>
      )}
      <NotRead problem={problem} again={list.again} />
      {(list.reading || (!photos && !problem)) && <Skeleton label="사진을 불러오는 중" height={photos ? 80 : 320} />}
      <div ref={end} />
      <Dialog open={picking} title="프로필 고르기" sheet onClose={() => setPicking(false)}>
        <Folders
          folders={folders}
          chosen={question.folder}
          onPick={(folder) => {
            setPicking(false);
            // All of a person is what one looks for first, not what came today.
            const recent = question.folder === undefined && RECENT.includes(question.view);
            if (folder === undefined) ask({ folder });
            else ask({ folder, view: recent ? 'all' : question.view });
          }}
        />
      </Dialog>
      {open !== undefined && (
        <Viewer
          id={open}
          photos={photos ?? []}
          more={more}
          back={title}
          place={at < 0 ? undefined : total === undefined ? `${count(at + 1)}번째` : `${count(at + 1)} / ${count(total)}`}
          editing={editing}
          onEditing={setEditing}
          onShow={(id) => show(id)}
          onClose={close}
          onChanged={changed}
        />
      )}
    </Page>
  );
}

const folderName = (folder: string, usernames: readonly string[] = []) =>
  usernames.length ? `${usernames.join(', ')} (${folder})` : folder || '폴더 없음';
