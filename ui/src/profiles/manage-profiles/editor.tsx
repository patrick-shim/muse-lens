// The form of one profile, for a new one and for changes.
import { Button, Segmented, TextField } from '../../parts/controls';
import { Notice, ProblemNotice } from '../../parts/display';
import { count } from '../../words/format';
import { Dialog } from '../../parts/layout';
import type { Problem } from '../requests';
import { requestProblem } from '../../words/words';
import { useProfileForm, type EditorProps } from './form';
import { Skipped } from './skipped';
import { labelOf, lastCheck, pasted, PRIORITIES } from './words';
import { say } from '../../words/say';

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
    ? say('On the server now: {name} · {folder}', { name: problem.profile.username, folder: problem.profile.folder ?? '' })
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
      title={creating ? say('Add a profile') : (base ? labelOf(base) : '')}
      onClose={props.onClose}
      footer={
        archived ? (
          <Button tone="primary" icon="rotate-ccw" onClick={() => props.onRestore(base!)}>
            {say('Put back')}
          </Button>
        ) : (
          <>
            {!creating && (
              <Button tone="danger" disabled={saving} onClick={() => form.setRemoving(true)}>
                {say('Remove from collecting')}
              </Button>
            )}
            <Button tone="primary" type="submit" form="manage-profile" disabled={saving}>
              {saving ? say('Saving') : creating ? say('Add') : say('Save')}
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
          title={say('Remove it from collecting?')}
          actions={
            <>
              <Button tone="primary" disabled={saving} onClick={form.remove}>
                {say('Remove from collecting')}
              </Button>
              <Button onClick={() => form.setRemoving(false)}>{say('Cancel')}</Button>
            </>
          }
        >
          {say('The photos on the NAS and the records are not deleted. Only new photos are no longer collected. You can put it back at any time under \'Removed\'.')}
        </Notice>
      )}
      {base && (
        <p className="sui-muted">
          {[say('Photos: {count}', { count: count(base.photos) }), lastCheck(base), archived && say('removed from collecting')].filter(Boolean).join(' · ')}
        </p>
      )}
      {base && props.beside?.(base)}
      <form id="manage-profile" className="manage-form" onSubmit={form.save}>
        <TextField
          label={say('Instagram name')}
          value={form.username}
          required
          maxLength={200}
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          autoFocus={creating}
          disabled={archived}
          readOnly={saving}
          note={creating ? say('Paste the name or the address of the profile') : say('English letters, digits, periods, underscores')}
          {...(nameProblem ? { problem: nameProblem } : {})}
          onChange={(event) => form.setUsername(pasted(event.target.value))}
        />
        <TextField
          label={say('NAS folder')}
          icon="folder"
          value={form.folder}
          required
          disabled={archived}
          readOnly={saving}
          note={creating ? say('The same as the name unless you change it') : say('Counts from the next collection on')}
          {...(folderProblem ? { problem: folderProblem } : {})}
          onChange={(event) => form.setFolder(event.target.value)}
        />
        {!archived && (
          <div className="sui-field">
            <span className="manage-label">{say('Priority')}</span>
            <div>
              <Segmented
                label={say('Priority')}
                options={PRIORITIES}
                value={form.priority}
                onChange={form.setPriority}
              />
            </div>
            <p className="sui-field-note">
              {say('When all are collected, higher ones come first. A collection that is running keeps its order.')}
            </p>
          </div>
        )}
      </form>
      {base && !archived && <Skipped key={base.id} profile={base.id} requests={props.requests} />}
    </Dialog>
  );
}
