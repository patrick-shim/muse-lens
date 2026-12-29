// What breaks down between two things that somebody does: a part that stays away until it comes
// back, or a program that ends at once and is there again.
import { sleep } from './waiting.mjs';

export class Trouble {
  #random;
  #note;
  #away = new Set();
  #parts;
  #sudden;
  constructor({ site, server, apps, random, note }) {
    this.#random = random;
    this.#note = note;
    const database = { name: 'the database', off: () => server.database.kill(), on: () => server.database.switchOn() };
    this.#parts = [
      // Without its database it ends again, and Docker, that would start it until there is one, is not here.
      { name: 'the server', off: () => server.kill(), on: async () => { if (this.#away.has(database)) await this.#back(database); await server.start(); } },
      database,
      { name: 'the storage', off: () => server.storage.leave(), on: () => server.storage.comeBack() },
      { name: 'Instagram', off: () => { site.offline = true; }, on: () => { site.offline = false; } },
    ];
    // The app is there again at once, or nobody could press anything.
    this.#sudden = apps.flatMap((app, index) => {
      const of = apps.length > 1 ? ` of computer ${index + 1}` : '';
      return [
        { name: `the app${of} was killed`, does: async () => { await app.kill(); await app.start(); } },
        { name: `the app${of} was closed and opened`, does: async () => { await app.quit(); await app.start(); } },
        { name: `the engine${of} broke down`, does: () => app.killEngine().catch(() => {}) },
      ];
    });
  }
  #any(some) { return some[Math.floor(this.#random() * some.length)]; }

  async #back(part) {
    this.#away.delete(part);
    await part.on();
    this.#note(`(${part.name} is back)`);
  }
  async #next() {
    if (this.#random() < 0.4) {
      const { name, does } = this.#any(this.#sudden);
      await does();
      return this.#note(`(${name})`);
    }
    const part = this.#any(this.#parts);
    if (this.#away.has(part)) return this.#back(part);
    this.#away.add(part);
    await part.off();
    this.#note(`(${part.name} is away)`);
  }

  /** So many turns with trouble before almost half of them, and at the end everything is back. */
  async during(turns, turn) {
    try {
      for (let count = 0; count < turns; count++) {
        if (this.#random() < 0.45) await this.#next();
        await turn();
        await sleep(this.#random() < 0.5 ? 0 : this.#random() * 9_000);
      }
    } finally {
      for (const part of [...this.#away]) if (this.#away.has(part)) await this.#back(part);
    }
  }
}
