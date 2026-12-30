// The settings of the apps, for all computers and for one of them. The generated list says which
// there are, so one that is new there does not compile here until it has a place.
import { useEffect, useState } from 'react';
import { Button, Panel, Segmented, Select, SettingRow, nameOf, settingWords, Switch, TextField, type Language } from 'muselens-ui';
import { APP_SETTINGS, type AppSettingName } from '../../../generated/app-settings';
import type { AppSettingValue, ComputerSettings } from '../../../generated/web-v1';
import type { SettingsNow } from './data';

const EVERYBODY = '';
const THEMES: Record<string, string> = { system: '시스템', light: '밝게', dark: '어둡게' };
const LEVELS: Record<string, string> = { debug: '모두', info: '보통', warn: '경고부터', error: '오류만' };
const minutes = (value: unknown) => (value === 0 ? '안 함' : `${String(value)}분`);
const megabytes = (value: unknown) => `${String(value)}MB`;

type Way = {
  /** What a value is called. Without it, it is a switch or a text. */
  label?: (value: unknown) => string;
  note?: string;
  /** Has no row: only in the app itself, or by `muselens server app-settings`. */
  elsewhere?: true;
};
const WAYS: Record<AppSettingName, Way> = {
  auto_resume: {},
  notify: {},
  language: { label: (value) => nameOf(value as Language) },
  theme: { label: (value) => THEMES[String(value)] ?? String(value) },
  start_minimized: { note: '켜거나 새 버전으로 바뀔 때 창이 저절로 올라오지 않습니다.' },
  auto_minimize: { label: minutes, note: '창만 내려가고 수집은 계속합니다.' },
  ticker: {},
  detailed_tracing: { note: '문제의 원인을 찾을 때만 켭니다.' },
  send_logs: {},
  log_level: { label: (value) => LEVELS[String(value)] ?? String(value) },
  log_keep_mb: { label: megabytes },
  caption_model: {},
  ollama_address: {},
  // Photos go to a computer only after its owner agreed in the app that sends them.
  caption_computers: { elsewhere: true },
  // It protects the account.
  limit_rest_hours: { elsewhere: true },
};
const GROUPS: readonly { title: string; names: readonly AppSettingName[] }[] = [
  { title: '수집', names: ['auto_resume', 'notify'] },
  { title: '창과 화면', names: ['language', 'theme', 'start_minimized', 'auto_minimize', 'ticker'] },
  { title: '기록', names: ['detailed_tracing', 'send_logs', 'log_level', 'log_keep_mb'] },
  { title: '캡션을 처음 켤 때', names: ['caption_model', 'ollama_address'] },
];
/** Where the words of the list say more than a row needs. */
const TITLES: Partial<Record<AppSettingName, string>> = {
  caption_model: '먼저 권할 모델',
  ollama_address: '그 컴퓨터에서 Ollama를 찾을 주소',
  log_keep_mb: '서버에 닿지 않을 때 모아 둘 크기',
};
const WHEN = { at_once: '', next_start: '다음에 앱을 켤 때부터 적용됩니다.', next_job: '다음 수집부터 적용됩니다.' };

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

export function AppsPanel({ now: { facts, change } }: { now: SettingsNow['apps'] }) {
  const [chosen, setChosen] = useState(EVERYBODY);
  if (!facts) return null;
  const computers = facts.computers.filter(({ connected }) => connected);
  // It may have been disconnected meanwhile.
  const computer = computers.find(({ id }) => id === chosen);
  const values = computer?.settings ?? facts.all;
  const own = (name: AppSettingName) => (one: ComputerSettings) => one.settings[name]?.from === 'computer';
  const place = (name: AppSettingName, held: AppSettingValue) => {
    if (computer) return held.from === 'computer' ? `${computer.name}에만 따로 정했습니다.` : '';
    const others = computers.filter(own(name)).map((one) => one.name);
    return others.length ? `따로 정한 컴퓨터: ${others.join(', ')}` : '';
  };
  return (
    <Panel
      title="컴퓨터의 앱"
      className="set-panel"
      action={
        <Select
          label="설정할 컴퓨터"
          hideLabel
          value={computer?.id ?? EVERYBODY}
          onChange={setChosen}
          options={[{ value: EVERYBODY, label: '모든 컴퓨터' }, ...computers.map(({ id, name }) => ({ value: id, label: name }))]}
        />
      }
    >
      <p className="sui-muted">
        {computer
          ? `${computer.name}에만 적용됩니다. 따로 정하지 않은 것은 모든 컴퓨터의 값을 따릅니다.`
          : '따로 정하지 않은 컴퓨터에 모두 적용됩니다. 한 대만 바꾸려면 컴퓨터를 골라 주세요.'}
      </p>
      <div className="set-groups">
        {GROUPS.map(({ title, names }) => (
          <section key={title}>
            <h3>{title}</h3>
            {names.map((name) => {
              const held = values[name];
              if (!held) return null;
              const words = TITLES[name] ?? settingWords(name);
              const note = [WAYS[name].note, WHEN[APP_SETTINGS[name].applies], place(name, held)].filter(Boolean).join(' ');
              return (
                <SettingRow key={name} title={words} note={note}>
                  <Value name={name} title={words} value={held.value} onChange={(value) => change(name, value, computer?.id)} />
                  {computer && held.from === 'computer' && (
                    <Button tone="quiet" onClick={() => change(name, null, computer.id)}>
                      공통 값 쓰기
                    </Button>
                  )}
                </SettingRow>
              );
            })}
          </section>
        ))}
      </div>
    </Panel>
  );
}
