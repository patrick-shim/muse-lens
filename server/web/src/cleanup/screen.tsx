// Tidying up the archive, open at home only. Nothing moves unless the owner chose it here.
import { useEffect, useState } from 'react';
import { Page, PageHead, Segmented, count, fileSize } from 'muselens-ui';
import type {
  SamePage,
  SamePhoto,
  SimilarGroup,
  SimilarPage,
  TrashPage,
  TrashedPhoto,
} from '../../../generated/web-v1';
import { usePages, viewOf, type View } from './data';
import { NasCheck } from './nas';
import { Same } from './same';
import { Similar } from './similar';
import { Trash } from './trash';

const OPTIONS: readonly { value: View; label: string }[] = [
  { value: 'same', label: '똑같은 사진' },
  { value: 'similar', label: '비슷한 사진' },
  { value: 'trash', label: '휴지통' },
  { value: 'nas', label: 'NAS 확인' },
];

function Head({ view, title, lead, onView }: { view: View; title: string; lead: string; onView: (view: View) => void }) {
  return (
    <PageHead title={title} lead={lead}>
      <div className="cln-views">
        <Segmented label="보기" options={OPTIONS} value={view} onChange={onView} />
      </div>
    </PageHead>
  );
}
const how = (many: number | undefined, unit: string) => (many === undefined ? '' : ` ${count(many)}${unit}`);
type Shown = { onView: (view: View) => void };

function SameView({ onView }: Shown) {
  const list = usePages<SamePage, SamePhoto>(
    '/web/v1/duplicates/same',
    (page) => page.photos,
    (photo) => photo.copies.some((copy) => copy.moving),
  );
  return (
    <>
      <Head view="same" title={`똑같은 사진${how(list.page?.total, '묶음')}`} lead="직접 고르기 전에는 어떤 파일도 옮기지 않습니다." onView={onView} />
      <Same list={list} />
    </>
  );
}
function SimilarView({ onView }: Shown) {
  const list = usePages<SimilarPage, SimilarGroup>('/web/v1/duplicates/similar', (page) => page.groups, () => false);
  return (
    <>
      <Head view="similar" title={`비슷한 사진${how(list.page?.total, '묶음')}`} lead="묶어서 보여 주기만 하고 옮기지 않습니다." onView={onView} />
      <Similar list={list} />
    </>
  );
}
function TrashView({ onView }: Shown) {
  const list = usePages<TrashPage, TrashedPhoto>('/web/v1/trash', (page) => page.photos, (file) => file.moving || file.deleting);
  const size = list.page?.total ? ` 모두 ${fileSize(list.page.bytes)}입니다.` : '';
  return (
    <>
      <Head view="trash" title={`휴지통${how(list.page?.total, '장')}`} lead={`저절로 지워지지 않습니다.${size}`} onView={onView} />
      <Trash list={list} />
    </>
  );
}
function NasView({ onView }: Shown) {
  return (
    <>
      <Head view="nas" title="NAS 확인" lead="NAS에서 직접 더하거나 지우거나 이름을 바꾼 사진을 앱의 기록에 맞춥니다. NAS의 파일은 바꾸지 않습니다." onView={onView} />
      <NasCheck />
    </>
  );
}
const SHOWN = { same: SameView, similar: SimilarView, trash: TrashView, nas: NasView };

export function CleanupScreen() {
  const [view, setView] = useState(() => viewOf(location.search));
  useEffect(() => {
    const back = () => setView(viewOf(location.search));
    addEventListener('popstate', back);
    return () => removeEventListener('popstate', back);
  }, []);
  const View = SHOWN[view];
  return (
    <Page>
      <View
        onView={(next) => {
          history.replaceState(null, '', `/app/cleanup?view=${next}`);
          setView(next);
          scrollTo(0, 0);
        }}
      />
    </Page>
  );
}
