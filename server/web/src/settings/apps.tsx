// The settings of the apps, for all computers and for one of them. The generated list says which
// there are, so one that is new there does not compile here until it has a place.
import { useEffect, useState, type ReactNode } from 'react';
import { Button, Panel, Segmented, Select, SettingRow, nameOf, settingWords, Switch, TextField, inEachLanguage, type Language } from 'muselens-ui';
import { APP_SETTINGS, type AppSettingName } from '../../../generated/app-settings';
import type { AppSettingValue, ComputerSettings } from '../../../generated/web-v1';
import { say } from '../words/say';
import type { SettingsNow } from './data';

const EVERYBODY = '';
const THEMES: Readonly<Record<string, string>> = inEachLanguage(() => ({ system: say('As the computer'), light: say('Light'), dark: say('Dark') }));
const LEVELS: Readonly<Record<string, string>> = inEachLanguage(() => ({ debug: say('Everything'), info: say('Normal'), warn: say('Warnings'), error: say('Errors only') }));
const megabytes = (value: unknown) => `${String(value)}MB`;

type Way = {
  title?: string;
  /** What a value is called. Without it, it is a switch or a text. */
  label?: (value: unknown) => string;
  note?: string;
  /** Has no row: only in the app itself, or by `muselens server app-settings`. */
  elsewhere?: true;
};
const WAYS: Readonly<Record<AppSettingName, Way>> = inEachLanguage(() => ({
  auto_resume: { note: say('After a restart or an update it continues where it stopped.') },
  notify: { note: say('The computer itself tells when a collection is done or needs you.') },
  language: { label: (value) => nameOf(value as Language), note: say('What is chosen for all computers is the language of these pages, too.') },
  theme: { label: (value) => THEMES[String(value)] ?? String(value) },
  start_minimized: { note: say('The window does not come up by itself when the app starts or gets a new version.') },
  auto_minimize: { label: (value) => (value === 0 ? say('Never') : say('{minutes} min', { minutes: String(value) })), note: say('Only the window goes down. Collecting continues.') },
  ticker: {},
  detailed_tracing: { note: say('Turn it on only to find the cause of a problem.') },
  send_logs: { note: say('Then the server can show what went wrong on any of them.') },
  log_level: { label: (value) => LEVELS[String(value)] ?? String(value) },
  log_keep_mb: { title: say('Room for logs while the server is away'), label: megabytes },
  caption_model: { title: say('Model to suggest first'), note: say('The app downloads it when captions are turned on there.') },
  ollama_address: { title: say('Where the computer finds Ollama') },
  // Photos go to a computer only after its owner agreed in the app that sends them.
  caption_computers: { elsewhere: true },
  // It protects the account.
  limit_rest_hours: { elsewhere: true },
}));
const WHEN = inEachLanguage(() => ({ at_once: '', next_start: say('Counts from the next start of the app.'), next_job: say('Counts from the next collection.') }));

/** Sent when the field is left or Enter is pressed. What is refused goes back. */
function Text({ label, value, onChange }: { label: string; value: string; onChange: (value: string) => void }) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const keep = () => {
    const next = text.trim();
    if (next && next !== value) onChange(next);
    setText(value);
  };
  return (
    <TextField
      label={label}
      hideLabel
      value={text}
      onChange={(event) => setText(event.target.value)}
      onBlur={keep}
      onKeyDown={(event) => event.key === 'Enter' && keep()}
    />
  );
}

function Value({ name, title, value, onChange }: { name: AppSettingName; title: string; value: unknown; onChange: (value: unknown) => void }) {
  const setting = APP_SETTINGS[name];
  const { label } = WAYS[name];
  if (typeof value === 'boolean') return <Switch label={title} checked={value} onChange={onChange} />;
  if (!label || !('values' in setting)) return <Text label={title} value={String(value)} onChange={onChange} />;
  const values: readonly unknown[] = setting.values;
  return (
    <Segmented
      label={title}
      value={String(value)}
      onChange={(next) => onChange(values.find((one) => String(one) === next))}
      options={values.map((one) => ({ value: String(one), label: label(one) }))}
    />
  );
}

/** Whose settings are shown: those of all computers, or of one of them. */
export function useWhose({ facts }: SettingsNow['apps']) {
  const [chosen, setChosen] = useState(EVERYBODY);
  const computers = facts?.computers.filter(({ connected }) => connected) ?? [];
  // It may have been disconnected meanwhile.
  return { computers, computer: computers.find(({ id }) => id === chosen), choose: setChosen };
}
export type Whose = ReturnType<typeof useWhose>;

function WhoseSelect({ computers, computer, choose }: Whose) {
  return (
    <Select
      label={say('Whose settings')}
      hideLabel
      value={computer?.id ?? EVERYBODY}
      onChange={choose}
      options={[{ value: EVERYBODY, label: say('All computers') }, ...computers.map(({ id, name }) => ({ value: id, label: name }))]}
    />
  );
}

type Rows = { names: readonly AppSettingName[]; apps: SettingsNow['apps']; whose: Whose };
export function AppRows({ names, apps: { facts, change }, whose: { computers, computer } }: Rows) {
  if (!facts) return null;
  const values = computer?.settings ?? facts.all;
  const own = (name: AppSettingName) => (one: ComputerSettings) => one.settings[name]?.from === 'computer';
  const place = (name: AppSettingName, held: AppSettingValue) => {
    if (computer) return held.from === 'computer' ? say('Set for {computer} alone.', { computer: computer.name }) : '';
    const others = computers.filter(own(name)).map((one) => one.name);
    return others.length ? say('With a value of their own: {computers}', { computers: others.join(', ') }) : '';
  };
  return names.map((name) => {
    const held = values[name];
    if (!held || WAYS[name].elsewhere) return null;
    const title = WAYS[name].title ?? settingWords(name);
    const note = [WAYS[name].note, WHEN[APP_SETTINGS[name].applies], place(name, held)].filter(Boolean).join(' ');
    return (
      <SettingRow key={name} title={title} note={note}>
        <Value name={name} title={title} value={held.value} onChange={(value) => void change(name, value, computer?.id)} />
        {computer && held.from === 'computer' && (
          <Button tone="quiet" onClick={() => void change(name, null, computer.id)}>
            {say('As all computers')}
          </Button>
        )}
      </SettingRow>
    );
  });
}

/** Settings that a computer may have for itself, with the choice whose they are. */
export function AppsPanel({ title, lead, children, ...rows }: Rows & { title: string; lead?: string; children?: ReactNode }) {
  const { computer } = rows.whose;
  if (!rows.apps.facts) return null;
  return (
    <Panel title={title} action={<WhoseSelect {...rows.whose} />}>
      <p className="sui-muted">
        {[lead, computer ? say('These count for {computer} alone. What it has no value for follows all computers.', { computer: computer.name }) : ''].filter(Boolean).join(' ')}
      </p>
      <AppRows {...rows} />
      {children}
    </Panel>
  );
}
