// An owner who changes their mind all the time: another profile while one is collected, back again,
// the same button many times, stop, pause and go on in any order. The app does what was said last,
// or says why not, and no profile stands in the way of another.
import assert from 'node:assert/strict';

/** Words that would mean that the app lost its way. */
const LOST = /앱에서 생긴 문제|까닭을 알 수 없이|기록이 서로 맞지 않습니다/;

export class Owner {
  #app;
  #accounts;
  #random;
  #tell;
  #trail;
  #name;
  /** With two computers they share what was done last, and each says which one it is. */
  constructor({ app, accounts, random, tell, server, trail = [], name = '' }) {
    if (server) this.#turns['ended on the server'] = () => this.#ends(server);
    this.#trail = trail;
    this.#name = name && `${name}: `;
    this.#app = app;
    this.#accounts = accounts;
    this.#random = random;
    this.#tell = tell;
  }

  any(some) { return some[Math.floor(this.#random() * some.length)]; }

  /** What was done last, for the message of a failure. */
  get trail() { return `\n  ${this.#trail.slice(-14).join('\n  ')}`; }
  note(text) {
    this.#trail.push(text);
    this.#tell(`     ${text}`);
  }

  #heard(words, { code, answers }) {
    const { error } = answers.at(-1) ?? {};
    this.note(`${this.#name}${words.join(' ')} -> ${code === 0 ? 'done' : `${error?.code}: ${error?.message}`}`);
    if (code !== 0 && (LOST.test(error?.message) || ['failed', 'unknown_request'].includes(error?.code))) throw new Error(`the app lost its way${this.trail}`);
    return code === 0;
  }
  async press(...words) { return this.#heard(words, await this.#app.run(words)); }

  /** What the owner may do at any time. */
  #turns = {
    choose: async () => {
      const account = this.any(this.#accounts);
      if (await this.press('choose', account)) assert.equal((await this.#app.status()).engine.selected, account, this.trail);
    },
    collect: async () => {
      const account = this.any(this.#accounts);
      if (await this.press('collect', account, '--switch')) await this.#works(account);
    },
    everyone: () => this.press('collect', '--all'),
    start: () => this.press('collect'),
    pause: () => this.press('pause'),
    stop: () => this.press('stop'),
    resume: () => this.press('resume'),
    retry: () => this.press('retry'),
    page: () => this.press('instagram'),
    'page back': () => this.press('instagram', '--done'),
    'the same at once': async () => {
      const words = this.any([['pause'], ['stop'], ['resume'], ['collect'], ['choose', this.any(this.#accounts)], ['collect', this.any(this.#accounts), '--switch']]);
      for (const answer of await Promise.all(Array.from({ length: 5 }, () => this.#app.run(words)))) this.#heard(words, answer);
    },
    'stop and another': async () => {
      await this.press('stop');
      const account = this.any(this.#accounts);
      if (await this.press('choose', account)) assert.equal((await this.#app.status()).engine.selected, account, this.trail);
    },
  };
  /** What was asked for last is what is done. */
  async #works(account) {
    const { run, engine } = await this.#app.status();
    if (['working', 'waiting'].includes(run.state) && run.profile) assert.equal(run.profile, account, this.trail);
    assert.equal(engine.selected, account, this.trail);
  }

  /** On the server's own screen they end one job, also one that is worked on, or all that wait. */
  async #ends(server) {
    try {
      const { jobs } = await server.ask('jobs', 'list');
      const which = jobs.length && this.#random() < 0.5 ? [this.any(jobs).id] : ['--all-waiting'];
      const ended = await server.answers('jobs', 'cancel', ...which, '--yes');
      this.note(`ended on the server: ${ended.flatMap(({ profile }) => profile ?? []).join(', ') || 'nothing'}`);
    } catch (error) {
      // It is away, or a photo of the job is only being stored.
      this.note(`not ended on the server: ${error.message.slice(0, 160)}`);
    }
  }

  /** One thing that comes to their mind. */
  async turn() {
    await this.#turns[this.any(Object.keys(this.#turns))]();
    const { run } = await this.#app.status();
    assert.ok(!run.situation || !['problem', 'server_disagrees', 'server_unread'].includes(run.situation), `it says ${run.situation} after${this.trail}`);
  }

  async stops() {
    await this.#app.run(['instagram', '--done']);
    await this.#app.run(['stop']);
  }
  /** Nothing of all that stands in the way of any profile now. */
  async collectsAll() {
    await this.stops();
    for (const account of this.#accounts) {
      await this.#app.finish('collect', account).catch((error) => { throw new Error(`${error.message}${this.trail}`); });
    }
  }
}
