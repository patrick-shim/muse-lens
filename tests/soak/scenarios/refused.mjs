import { readFileSync } from 'node:fs';
import { Road, moves } from '../world/road.mjs';

export const title = 'each kind of refusal, once at the request that can get it: the app does what the server says, and asks the owner only where only they can help';

/** Where a refusal comes from, as the engine asks. */
const PATHS = {
  claim: /\/jobs\/claim$/,
  heartbeat: /\/jobs\/[^/]+\/heartbeat$/,
  list: /\/discoveries$/,
  inspect: /\/posts\/[^/]+\/inspect$/,
  preflight: /\/assets\/preflight$/,
  analysis: /\/analysis$/,
  begin: /\/uploads\/init$/,
  send: /\/uploads\/[^/]+\/content$/,
  seal: /\/posts\/[^/]+\/seal$/,
  end: /\/complete$/,
};
const MET = [
  ['claim', 'places_taken'], ['claim', 'archive_away'], ['claim', 'job_settling'], ['heartbeat', 'job_in_use'], ['send', 'request_slow'],
  ['inspect', 'lease_expired'], ['preflight', 'lease_lost'], ['begin', 'lease_renewed'], ['list', 'list_out_of_order'], ['end', 'posts_unfinished'],
  ['inspect', 'post_unlisted'], ['inspect', 'slides_differ'], ['preflight', 'photo_set_aside'], ['analysis', 'report_differs'],
  ['begin', 'upload_closed'], ['send', 'upload_cut'], ['seal', 'slides_unfinished'],
  ['claim', 'run_over'], ['claim', 'job_old'], ['claim', 'run_unknown'], ['heartbeat', 'job_unknown'], ['list', 'answer_differs'], ['inspect', 'job_over'], ['end', 'job_unsettled'],
  ['claim', 'profile_taken'], ['preflight', 'record_broken'],
  ['claim', 'archive_off'], ['claim', 'settings_missing'], ['claim', 'model_unapproved'],
];
const STATUS = { Invalid: 422, Unauthorized: 401, NotFound: 404, Conflict: 409, Unavailable: 503 };
/** The table of the server itself. */
const TABLE = new Map([...readFileSync(new URL('../../../server/crates/core/src/base/refusals.rs', import.meta.url), 'utf8')
  .matchAll(/^ {4}\w+ = "(\w+)", (\w+) "(\w+)", (\w+);$/gm)]
  .map(([, reason, kind, code, does]) => [reason, { reason, code, status: STATUS[kind], does: does.replace(/(?!^)[A-Z]/g, (big) => `_${big}`).toLowerCase() }]));

export async function run({ site, server, app, account, other, tell }) {
  const to = Number(new URL(server.address).port);
  const road = await Road.open({ port: to - 1, to });
  const wrong = [];
  await moves(app, server, road.address);
  try {
    for (const [index, [at, reason]] of MET.entries()) {
      const refusal = TABLE.get(reason);
      const profile = index % 2 ? other : account;
      site.open(profile, [['person', 'person'], ['person']]);
      const met = road.refuse(PATHS[at], refusal);
      const began = Date.now();
      const { code, answers } = await app.run(['collect', profile, '--wait', '--timeout', '240']);
      const { run } = await app.status();
      road.letThrough();
      // Only one profile was asked for, so there is no other one to pass on to.
      const alone = refusal.does === 'pass_profile' && run.situation === 'unfinished_before';
      const owner = ['needs_owner', 'update_app'].includes(refusal.does);
      const ended = code === 0 ? 'done' : `${answers.at(-1)?.error?.code} ${run.state} ${run.situation ?? ''}`;
      tell(`   ${at} ${reason} (${refusal.does}, met ${met.met}): ${ended} after ${Math.round((Date.now() - began) / 1000)}s`);
      if (!met.met) wrong.push(`${at} ${reason} was never met`);
      // It may rest first and go on by itself. That asks nothing of the owner.
      else if (owner ? code === 0 : code !== 0 && !alone && !['working', 'waiting'].includes(run.state)) wrong.push(`${at} ${reason} is ${refusal.does}, but it ended with ${ended}`);
      // What was left out comes the next time.
      await app.finish('collect', profile);
    }
    await moves(app, server, server.address);
  } finally {
    await road.close();
  }
  if (wrong.length) throw new Error(wrong.join('\n  '));
}
