import { sleep, until } from '../world/waiting.mjs';

export const title = 'what the app and its engine did is in the log of the server, also from a time without it, and never a name';

const POSTS = [['person'], ['person', 'none', 'person'], ['person', 'person']];

/** Whole words that no line may have: who is collected, what the photos are called, and every secret of this server. */
async function nothingPrivate({ site, server, account }) {
  const stored = [...(await server.files()).keys()].flatMap((path) => path.split('/')).filter((name) => name.length > 2 && !name.startsWith('.'));
  const codes = site.accounts.get(account).map((post) => post.code);
  const secrets = await server.secrets();
  if (!codes.length || !stored.length || !secrets.length) throw new Error('nothing to look for');
  const words = new Map([[account, 'the account'], ...codes.map((code) => [code, 'a post']), ...stored.map((name) => [name, 'a folder or file']), ...secrets.map((secret) => [secret, 'a secret'])]);
  for (const name of ['sessionid', 'ds_user_id', 'csrftoken', 'Bearer ', 'data:image']) words.set(name, 'what only a secret or a picture has');
  const said = await server.said();
  for (const line of said.split('\n'))
    // The secret itself is not repeated here.
    for (const [word, what] of words) if (line.includes(word)) throw new Error(`a line has ${what}: ${line.replaceAll(word, '…').slice(0, 400)}`);
}

export async function run({ site, server, app, account }) {
  const sending = async () => (await app.ask(['log-sending'])).logs;
  const mine = async () => (await server.lines()).filter(({ service }) => ['muselens-app', 'muselens-engine'].includes(service));
  const collected = async () => {
    const began = Date.now();
    await app.finish('collect', account);
    return Date.now() - began;
  };
  const all = async () => {
    await until('every line to be with the server', 240, async () => {
      const { state, waiting_bytes: waiting, refused } = await sending();
      if (refused) throw new Error(`the server refused ${refused} lines`);
      return state === 'sent' && waiting < 4096;
    });
    return mine();
  };

  site.open(account, POSTS);
  const usual = await collected();
  const first = await all();
  for (const event of ['download_end', 'request', 'run_ended']) if (!first.some((line) => line.event === event)) throw new Error(`the server has no ${event}`);
  const engine = first.filter(({ service, trace_id: job }) => service === 'muselens-engine' && job);
  if (new Set(engine.map((line) => line.trace_id)).size === 0 || !engine.some((line) => line.profile_id && line.computer_id)) throw new Error('a line does not say which job, profile and computer it is of');

  // Lines wait here while the server is away, and are there once afterwards.
  await server.stop();
  await app.ask(['log-sending', 'on', '--level', 'debug']);
  await until('the app to see that the server is away', 180, async () => (await sending()).state === 'no_answer');
  const { waiting_bytes: waiting } = await sending();
  if (!waiting) throw new Error('nothing waits for the server');
  await sleep(5_000);
  await server.start();
  await app.settle(account);
  site.open(account, POSTS);
  const after = await collected();
  const lines = await all();
  const ids = lines.map((line) => line.line_id);
  if (lines.length <= first.length || new Set(ids).size !== ids.length) throw new Error(`${lines.length} lines, ${new Set(ids).size} of them different, ${first.length} before`);
  if (!lines.some(({ level }) => level === 'debug')) throw new Error('no detail came although it was asked for');
  await nothingPrivate({ site, server, account });

  // Nobody saw the lines at the collector yet, so all of it is on this computer as well.
  const here = async () => (await app.logs(20_000)).filter(({ source, fields }) => source === 'app' && fields.code === 'run_progress').length;
  const again = async () => {
    const before = await here();
    site.open(account, POSTS);
    await collected();
    return (await here()) - before;
  };
  if ((await sending()).arrives || !(await again())) throw new Error('details are missing here although nobody knows whether they arrive');
  const arrives = (wanted) => until(`arriving to be ${wanted}`, 240, async () => (await sending()).arrives === wanted);
  await server.with('MUSELENS_LOG_DRIVER=journald', 'MUSELENS_LOGS_ARRIVE=yes');
  await app.settle(account);
  await arrives(true);
  if (await again()) throw new Error('the details are kept on this computer as well');
  // Cut off, everything stays here again, until they arrive once more.
  await server.stop();
  await app.ask(['status']);
  await arrives(false);
  await server.start();
  await app.settle(account);
  await arrives(true);
  if (await again()) throw new Error('the details are kept here again although they arrive');
  await server.with();
  await app.settle(account);
  await arrives(false);
  if (!(await again())) throw new Error('details are missing here after the server took it back');
  await all();
  const sent = (await mine()).length;

  // Without it the same work takes as long.
  await app.ask(['log-sending', 'off']);
  site.open(account, POSTS);
  const without = await collected();
  console.log(`          ${lines.length} lines; the collections took ${usual}, ${after} (every detail) and ${without} ms (none sent)`);
  if ((await mine()).length > sent + 5) throw new Error('lines came although none were wanted');
  await app.ask(['log-sending', 'on', '--level', 'info']);
}
