// The form of one profile, for a new one and for changes.
import { Button, Segmented, TextField } from '../../parts/controls';
import { Notice, ProblemNotice } from '../../parts/display';
import { ago, count } from '../../words/format';
import { Dialog } from '../../parts/layout';
import type { Problem } from '../requests';
import { requestProblem } from '../../words/words';
import { useProfileForm, type EditorProps } from './form';
import { Skipped } from './skipped';
import { labelOf, pasted, PRIORITIES } from './words';

/** What was refused, at the field it is about where there is one. */
function refusals(problem: Problem | undefined) {
  const nameProblem =
    problem?.code === 'profile_exists'
      ? `${requestProblem(problem.code).title}. ${requestProblem(problem.code).youCan}`
      : undefined;
  const folderProblem =
    problem && ['folder_taken', 'folder_retained', 'folder_name_long'].includes(problem.code)
      ? `${requestProblem(problem.code).title}. ${requestProblem(problem.code).youCan}`
      : undefined;
  const words = problem && !nameProblem && !folderProblem ? requestProblem(problem.code) : undefined;
  const changedNames = problem?.profile
    ? `지금 서버의 값: ${problem.profile.username} · ${problem.profile.folder ?? ''}`
    : undefined;
  return { nameProblem, folderProblem, words, changedNames };
}

export function Editor(props: EditorProps) {
  const form = useProfileForm(props);
  const { base, creating, archived, saving } = form;
  const { nameProblem = form.nameTrouble, folderProblem, words, changedNames } = refusals(form.problem);

  return (
    <Dialog
      sheet
      open={props.editing !== undefined}
      title={creating ? '프로필 추가' : (base ? labelOf(base) : '')}
      onClose={props.onClose}
      footer={
        archived ? (
          <Button tone="primary" icon="rotate-ccw" onClick={() => props.onRestore(base!)}>
            다시 넣기
          </Button>
        ) : (
          <>
            {!creating && (
              <Button tone="danger" disabled={saving} onClick={() => form.setRemoving(true)}>
                수집에서 빼기
              </Button>
            )}
            <Button tone="primary" type="submit" form="manage-profile" disabled={saving}>
              {saving ? '저장 중' : creating ? '추가' : '저장'}
            </Button>
          </>
        )
      }
    >
      {words && (
        <ProblemNotice words={words}>{changedNames}</ProblemNotice>
      )}
      {form.removing && (
        <Notice
          tone="warn"
          title="수집에서 뺄까요?"
          actions={
            <>
              <Button tone="primary" disabled={saving} onClick={form.remove}>
                수집에서 빼기
              </Button>
              <Button onClick={() => form.setRemoving(false)}>그만두기</Button>
            </>
          }
        >
          NAS의 사진과 수집 기록은 <b>지우지 않습니다</b>. 새 사진만 더 받지 않습니다. '뺀 프로필'에서 언제든
          다시 넣을 수 있습니다.
        </Notice>
      )}
      {base && (
        <p className="sui-muted">
          사진 {count(base.photos)}장 ·{' '}
          {base.last_check ? `${ago(new Date(base.last_check))} 확인` : base.photos > 0 ? '아직 끝까지 받지 않음' : '아직 수집 전'}
          {archived && ' · 수집에서 뺀 프로필입니다'}
        </p>
      )}
      <form id="manage-profile" className="manage-form" onSubmit={form.save}>
        <TextField
          label="인스타그램 이름"
          value={form.username}
          required
          maxLength={200}
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          autoFocus={creating}
          disabled={archived}
          readOnly={saving}
          note={creating ? '이름이나 프로필 주소를 붙여 넣으세요' : '영문, 숫자, 점, 밑줄'}
          {...(nameProblem ? { problem: nameProblem } : {})}
          onChange={(event) => form.setUsername(pasted(event.target.value))}
        />
        <TextField
          label="NAS 폴더"
          icon="folder"
          value={form.folder}
          required
          disabled={archived}
          readOnly={saving}
          note={creating ? '따로 정하지 않으면 이름과 같습니다' : '다음 수집부터 적용됩니다'}
          {...(folderProblem ? { problem: folderProblem } : {})}
          onChange={(event) => form.setFolder(event.target.value)}
        />
        {!archived && (
          <div className="sui-field">
            <span className="manage-label">우선순위</span>
            <div>
              <Segmented
                label="우선순위"
                options={PRIORITIES}
                value={form.priority}
                onChange={form.setPriority}
              />
            </div>
            <p className="sui-field-note">
              모두 수집할 때 높은 것부터 받습니다. 진행 중인 수집의 순서는 바뀌지 않습니다.
            </p>
          </div>
        )}
      </form>
      {base && !archived && <Skipped key={base.id} profile={base.id} requests={props.requests} />}
    </Dialog>
  );
}
