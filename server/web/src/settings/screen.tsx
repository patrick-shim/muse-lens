// The settings that the server keeps for the computers. Open at home only.
import { PHOTO_CHOICES, Page, PageHead, PaceSettings, Panel, Segmented, SettingRow, Skeleton } from 'muselens-ui';
import { NotRead, Refused } from '../base/reading';
import { AppsPanel } from './apps';
import { useSettings } from './data';
import { PasswordPanel } from './password';

export function SettingsScreen() {
  const { speed, photos, apps } = useSettings();
  const all = [speed, photos, apps];
  // The same trouble has one notice, whichever of them met it first.
  const problem = all.find((one) => one.problem)?.problem;
  const refused = all.find((one) => one.refused)?.refused;
  const read = () => all.forEach((one) => one.problem && one.read());
  const loading = all.some((one) => !one.facts && !one.problem);
  return (
    <Page>
      <PageHead title="설정" lead="앱에서 바꾼 것도 여기에 보이고, 여기서 바꾼 것은 앱이 받아 씁니다." />
      <NotRead problem={problem} again={read} />
      <Refused problem={refused} />
      {loading && <Skeleton height={320} />}
      {speed.facts && (
        <Panel title="모든 컴퓨터의 수집" className="set-panel">
          <PaceSettings pace={speed.facts} busy={speed.busy} onChange={speed.change} />
          {photos.facts && (
            <SettingRow
              title="받을 사진"
              note="하고 있는 수집은 시작할 때의 기준으로 끝까지 받고, 다음 수집부터 적용됩니다. 애매한 사진의 기준은 앱의 설정에서 저장된 사진을 보며 정할 수 있습니다."
            >
              <Segmented label="받을 사진" value={photos.facts.choice} onChange={(choice) => photos.change({ choice })} options={PHOTO_CHOICES} />
            </SettingRow>
          )}
        </Panel>
      )}
      <AppsPanel now={apps} />
      <PasswordPanel />
    </Page>
  );
}
