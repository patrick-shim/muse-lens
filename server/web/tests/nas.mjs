// The check of the NAS in the stand-in server. A run ends a little after it was asked for.
const now = () => new Date().toISOString();
const report = (more = {}) => ({
  files: 328_122, added: 0, moved: 0, edited: 0, missing: 0, unseen: 0, later: 0,
  changes: [], problems: [], problem_count: 0, renamed_folders: [], agrees: true, ...more,
});
const FOUND = report({
  added: 12, moved: 3, edited: 1, missing: 2, unseen: 4, later: 1,
  changes: [
    { kind: 'added', path: '데모 하루/여름 사진.jpg' },
    { kind: 'moved', path: '데모 하루/바다/demo_1_01.jpg', from: '데모 하루/demo_1_01.jpg' },
    { kind: 'missing', path: '데모 지우/demo_9_02.jpg' },
  ],
  problems: [
    { kind: 'damaged', path: '데모 하루/demo_7_01.jpg' },
    { kind: 'name_collision', path: '정리 전/Photo.JPG' },
  ],
  problem_count: 2,
  renamed_folders: [{ from: '데모 소라', to: '데모 소라 (새 이름)' }],
});

export class NasCheck {
  /** How long a run takes. */
  delay = 300;
  /** The next run does not work, for this reason. */
  fails = undefined;
  /** What the next run finds. */
  finds = FOUND;
  facts = {
    schedule: { on: false, every_hours: 1, full_at: 180 },
    last: { kind: 'quick', asked: true, began_at: now(), ended_at: now(), report: FOUND },
    full: { done: 0, of: 0 },
    question: {
      until: '2026-01-02T03:04:05Z', files: 240, folders: ['데모 유나'], declined: false,
      paths: ['데모 유나/demo_20_01.jpg', '데모 유나/demo_20_02.jpg'],
    },
  };
  change(path, body) {
    const { facts } = this;
    if (path.endsWith('/schedule')) {
      facts.schedule = body.schedule;
      const next = body.schedule.on ? new Date(Date.now() + 3_600_000).toISOString() : undefined;
      Object.assign(facts, { next_quick: next, next_full: next });
    } else if (path.endsWith('/answer')) {
      if (body.until !== facts.question?.until)
        return { status: 409, body: { code: 'another_question', message: '', retryable: false } };
      if (body.yes) this.#run('quick', () => (facts.question = undefined));
      else facts.question.declined = true;
    } else this.#run(body.kind);
    return { status: 200, body: facts };
  }
  #run(kind, after = () => {}) {
    const { facts } = this;
    facts.running = { kind, step: 'reading', done: 120, of: 480, since: now() };
    setTimeout(() => {
      delete facts.running;
      const ended = { kind, asked: true, began_at: now(), ended_at: now() };
      const result = this.fails ? { ...ended, failed: this.fails } : { ...ended, report: this.finds };
      if (kind === 'preview') facts.preview = result;
      else {
        facts.last = result;
        delete facts.preview;
      }
      this.fails = undefined;
      after();
    }, this.delay);
  }
}
