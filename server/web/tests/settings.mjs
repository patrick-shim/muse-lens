// The settings of the computers in the stand-in server.
import { readFileSync } from 'node:fs';

const listed = readFileSync(new URL('../../generated/app-settings.ts', import.meta.url), 'utf8');
const APP_SETTINGS = JSON.parse(/APP_SETTINGS = (\{[\s\S]*?\n\}) as const/.exec(listed)[1]);
const computer = (number, name, connected = true) => ({ id: `00000000-0000-4000-8000-${String(number).padStart(12, '0')}`, name, connected });

export class SettingsDesk {
  /** The next change is refused with this code. */
  refuses = undefined;
  password = 'the-password-now';
  speed = {
    speed: 'fast',
    offers: [['slow', 140, 300], ['normal', 60, 500], ['fast', 30, 1000]].map(([speed, minutes_for_100_posts, posts_a_day]) => ({ speed, minutes_for_100_posts, posts_a_day })),
    hours: { on: true, windows: [{ from: 540, to: 780 }, { from: 1020, to: 1320 }], begin_later: [{ computer: computer(2, '').id, name: '작업 PC', opens_at: '2026-01-02T00:34:00Z' }] },
    used: [],
    counted: { posts: 182, lists: 14, most_posts: 260 },
  };
  photos = { choice: 'person', any_trace_from: 0.291, person_from: 0.4 };
  #all = {};
  #own = { [computer(2, '').id]: { theme: 'dark' } };
  #computers = [computer(1, '거실 Mac'), computer(2, '작업 PC'), computer(3, '서재 노트북', false)];
  #settings(own) {
    const from = (name) => (name in own ? ['computer', own[name]] : name in this.#all ? ['all', this.#all[name]] : ['default', APP_SETTINGS[name].default]);
    return Object.fromEntries(Object.keys(APP_SETTINGS).map((name) => [name, { from: from(name)[0], value: from(name)[1] }]));
  }
  facts(path) {
    if (path.endsWith('/speed')) return this.speed;
    if (path.endsWith('/photo-choice')) return this.photos;
    return { all: this.#settings({}), computers: this.#computers.map((one) => ({ ...one, settings: this.#settings(this.#own[one.id] ?? {}) })) };
  }
  change(path, { change, computer, settings, current }) {
    if (path.endsWith('/password'))
      return current === this.password ? { status: 200, body: { changed: true } } : { status: 403, body: { code: 'wrong_password', message: '', retryable: false } };
    if (this.refuses) return { status: 409, body: { code: this.refuses, message: '', retryable: false } };
    if (path.endsWith('/speed')) {
      if (change.speed) this.speed.speed = change.speed;
      if (change.hours) Object.assign(this.speed.hours, change.hours);
      if (change.developing) this.speed.developing = change.developing === 'begin' ? { until: new Date(Date.now() + 72e5).toISOString(), posts_an_hour: 150 } : undefined;
      if (change.begin_now) this.speed.hours.begin_later = [];
      if (change.count) this.speed.counted = { posts: 0, lists: 0, most_posts: 500, since: '2026-01-02T03:04:05Z' };
    } else if (path.endsWith('/photo-choice')) this.photos.choice = change.choice;
    else {
      const place = computer ? (this.#own[computer] ??= {}) : this.#all;
      for (const [name, value] of Object.entries(settings)) {
        if (value === null) delete place[name];
        else place[name] = value;
      }
    }
    return { status: 200, body: this.facts(path) };
  }
}
export const isSettings = (path) => /^\/web\/v1\/(speed|photo-choice|app-settings|password)$/.test(path);
