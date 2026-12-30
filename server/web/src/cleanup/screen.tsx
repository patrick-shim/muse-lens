// Tidying up the archive, open at home only. Nothing moves unless the owner chose it here.
import { Page, PageHead, fileSize } from 'muselens-ui';
import type { SamePage, SamePhoto, SimilarGroup, SimilarPage, TrashPage, TrashedPhoto } from '../../../generated/web-v1';
import type { Place } from '../base/place';
import { viewOf } from '../frame/screens';
import { Views } from '../frame/views';
import { say } from '../words/say';
import { usePages } from './data';
import { NasCheck } from './nas';
import { Same } from './same';
import { Similar } from './similar';
import { Trash } from './trash';

type Shown = { place: Place };
function Head({ place, title, lead }: Shown & { title: string; lead: string }) {
  return (
    <>
      <PageHead title={title} lead={lead} />
      <Views of="cleanup" current={viewOf('cleanup', place.query)} />
    </>
  );
}

function SameView({ place }: Shown) {
  const list = usePages<SamePage, SamePhoto>(
    '/web/v1/duplicates/same',
    (page) => page.photos,
    (photo) => photo.copies.some((copy) => copy.moving),
  );
  return (
    <>
      <Head place={place} title={list.page ? say('{count} photo is there twice or more|{count} photos are there twice or more', { count: list.page.total }) : say('Identical photos')} lead={say('No file moves unless you choose it.')} />
      <Same list={list} />
    </>
  );
}
function SimilarView({ place }: Shown) {
  const list = usePages<SimilarPage, SimilarGroup>('/web/v1/duplicates/similar', (page) => page.groups, () => false);
  return (
    <>
      <Head place={place} title={list.page ? say('{count} group of similar photos|{count} groups of similar photos', { count: list.page.total }) : say('Similar photos')} lead={say('They are only shown together. Nothing moves.')} />
      <Similar list={list} />
    </>
  );
}
function TrashView({ place }: Shown) {
  const list = usePages<TrashPage, TrashedPhoto>('/web/v1/trash', (page) => page.photos, (file) => file.moving || file.deleting);
  const size = list.page?.total ? ` ${say('Together {size}.', { size: fileSize(list.page.bytes) })}` : '';
  return (
    <>
      <Head place={place} title={list.page?.total ? say('Trash, {count} photo|Trash, {count} photos', { count: list.page.total }) : say('Trash')} lead={`${say('Nothing is deleted by itself.')}${size}`} />
      <Trash list={list} />
    </>
  );
}
function NasView({ place }: Shown) {
  return (
    <>
      <Head place={place} title={say('NAS check')} lead={say('Finds photos that were added, deleted or renamed on the NAS itself and brings the records in line. The files stay as they are.')} />
      <NasCheck />
    </>
  );
}
const SHOWN = { same: SameView, similar: SimilarView, trash: TrashView, nas: NasView };

export function CleanupScreen({ place }: Shown) {
  const View = SHOWN[viewOf('cleanup', place.query)];
  return (
    <Page>
      <View place={place} />
    </Page>
  );
}
