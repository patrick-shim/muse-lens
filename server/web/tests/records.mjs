// The collections, the rules, the storage and the changes in the stand-in server.
import { readFileSync } from 'node:fs';

const rules = JSON.parse(readFileSync(new URL('../../crates/core/data/default_configuration.json', import.meta.url), 'utf8'));
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const id = (number) => `00000000-0000-4000-9000-${String(number).padStart(12, '0')}`;
const WAITS = 'Waiting for a browser client to claim this job.';
const PAGE = 20;

function job(number, state, minutes, more = {}) {
  const waits = ['queued', 'paused'].includes(state);
  return {
    id: id(number), job_type: 'scan', state, phase: state, created_at: ago(minutes), can_cancel: waits || ['leased', 'running'].includes(state),
    configuration_revision_id: 3, configuration_revision_number: 3, latest_run_id: waits ? null : id(number + 5000), run_state: null,
    pinned_username: null, queue_cancel_blocker: null, retry_at: null, upload_request_id: null, wait_reason: state === 'queued' ? WAITS : null, ...more,
  };
}
const revision = (number, active, selection, note, minutes) => ({
  id: number, revision_no: number, active, created_at: ago(minutes), created_by: 'admin', document: { ...rules, selection }, document_sha256: '', note, schema_version: 4,
});

export class Records {
  refuses = undefined;
  constructor(names) {
    const name = (number) => ({ pinned_username: names[number % names.length] });
    this.jobs = [
      ...[0, 1, 2].map((n) => job(n + 1, 'running', 12 + n, name(n))),
      job(4, 'processing', 40, { ...name(3), can_cancel: false, wait_reason: 'Waiting for server processing to settle.' }),
      job(5, 'paused', 55, { ...name(4), retry_at: new Date(Date.now() + 400 * 60_000).toISOString(), wait_reason: 'Waiting for the next eligible start.' }),
      job(6, 'queued', 60, { ...name(5), can_cancel: false, queue_cancel_blocker: 'browser_reserved' }),
      ...Array.from({ length: 12 }, (_, n) => job(n + 7, 'queued', 61, name(n + 6))),
      ...Array.from({ length: 45 }, (_, n) => job(n + 100, ['succeeded', 'succeeded', 'cancelled', 'succeeded', 'failed'][n % 5], 200 + n * 170, { ...name(n), ...(n === 0 && { posts_left: 120 }) })),
    ];
    this.schedule = null;
    this.configuration = {
      revisions: [
        revision(3, true, { date_from: '2026-01-01', date_to: null }, null, 2_000),
        revision(2, false, { date_from: null, date_to: null }, null, 30_000),
        revision(1, false, { date_from: '2025-06-01', date_to: '2025-12-31' }, null, 90_000),
      ],
    };
    this.storage = {
      archives: [{
        archive_uuid: id(9000), enabled: true, last_verified_at: ago(2), location_kind: 'server_storage', location_name: 'NAS', scanner_relative_prefix: null,
        scanner_source_id: null, storage_location_key: 'nas', updated_at: ago(40_000), updated_by: 'admin', verification_status: 'healthy',
      }],
      diagnostics: { control_version: 6, encrypted_connection: true, last_worker_contact: ago(1) },
      locations: [{ display_name: 'NAS', location_key: 'nas', location_kind: 'server_storage' }],
    };
    const event = (number, minutes, action, target_type, target_name, actor_name = null) => ({
      id: number, action, actor_type: actor_name ? 'client' : 'admin', actor_id: actor_name ? id(1) : 'admin', actor_name, target_type, target_id: '1', target_name, created_at: ago(minutes), detail: {},
    });
    this.audit = {
      events: [
        event(9, 12, 'campaign.create', 'campaign', null, '작업 PC'),
        event(8, 35, 'profile.update', 'profile', names[2]),
        event(7, 90, 'job.cancel_request', 'job', names[9]),
        event(6, 1500, 'configuration.activate', 'config_revision', null),
        event(5, 1502, 'configuration.create', 'config_revision', null),
        event(4, 1800, 'agent.rename', 'agent', '작업 PC'),
        event(3, 3100, 'profile.archive', 'profile', names[30]),
        event(2, 3300, 'session.login', 'admin_session', null),
      ],
    };
  }
  facts(path, query) {
    if (path.endsWith('/audit')) return this.audit;
    if (path.endsWith('/storage')) return this.storage;
    if (path.endsWith('/configuration')) return { ...this.configuration, document: this.configuration.revisions.find((one) => one.active).document };
    const over = ['succeeded', 'failed', 'cancelled'];
    const wanted = query.get('profile');
    const found = this.jobs.filter((one) => over.includes(one.state) === (query.get('view') === 'history') && (!wanted || one.pinned_username === wanted));
    const from = Number(query.get('older') ?? 0);
    return { jobs: found.slice(from, from + PAGE), older: from + PAGE < found.length ? String(from + PAGE) : null, all_enabled_schedule: this.schedule };
  }
  /** The photos to save are a part of the rules, so a choice makes a version of them, too. */
  choosesPhotos(choice) {
    const { document } = this.facts('/configuration');
    const made = this.change('/configuration', { document: { ...document, processing: { ...document.processing, photos: choice } } }).body;
    this.change(`/configuration/${made.id}/activate`, {});
  }
  change(path, body) {
    if (this.refuses) return { status: 409, body: { code: this.refuses, message: '', retryable: false } };
    const answer = (body) => ({ status: 200, body });
    const { revisions } = this.configuration;
    if (path.endsWith('/configuration')) {
      const made = { ...revision(revisions.length + 1, false, null, body.note ?? null, 0), document: body.document };
      revisions.unshift(made);
      return answer(made);
    }
    const [, used] = /configuration\/(\d+)\/activate$/.exec(path) ?? [];
    if (used) {
      for (const one of revisions) one.active = one.id === Number(used);
      return answer(this.facts('/configuration'));
    }
    if (path.endsWith('/storage')) {
      Object.assign(this.storage.archives[0], { enabled: body.enabled });
      return answer(this.storage);
    }
    const ended = body.jobs?.map((one) => one.job_id) ?? [path.split('/').at(-2)];
    for (const one of this.jobs) if (ended.includes(one.id)) Object.assign(one, { state: 'cancelled', can_cancel: false });
    return answer({ cancelled: ended.length });
  }
}
export const isRecords = (path) => /^\/web\/v1\/(jobs|configuration|storage|audit)(\/|$)/.test(path);
