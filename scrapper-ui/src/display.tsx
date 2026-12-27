import type { HTMLAttributes, ReactNode } from 'react';
import { classes } from './classes';
import { Icon, type IconName } from './icons';

export type Tone = 'ok' | 'warn' | 'bad';

export function Panel({
  title,
  action,
  children,
  className,
  ...props
}: Omit<HTMLAttributes<HTMLElement>, 'title'> & { title?: ReactNode; action?: ReactNode }) {
  return (
    <section {...props} className={classes('sui-panel', className)}>
      {(title || action) && (
        <div className="sui-panel-head">
          <h2>{title}</h2>
          {action}
        </div>
      )}
      {children}
    </section>
  );
}

export function Tag({ tone, children }: { tone?: Tone | 'select'; children: ReactNode }) {
  return (
    <span className="sui-tag" data-tone={tone}>
      {children}
    </span>
  );
}

/** A state in words with a mark whose shape, not only color, tells it apart. */
export function Status({ tone = 'ok', children }: { tone?: Tone | 'off'; children: ReactNode }) {
  return (
    <span className="sui-status" data-tone={tone}>
      {children}
    </span>
  );
}

/**
 * The gradient is for what is going on now. `still` is paused or waiting. An unknown
 * amount (`value` left out) is shown as unknown, not as zero.
 */
export function ProgressBar({
  label,
  value,
  max = 100,
  still = false,
}: {
  label: string;
  value?: number | undefined;
  max?: number;
  still?: boolean;
}) {
  const known = value !== undefined && max > 0;
  const share = known ? Math.min(100, Math.max(0, (value / max) * 100)) : 0;
  return (
    <div
      className="sui-progress"
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={known ? Math.round(share) : undefined}
      data-still={still ? '' : undefined}
      data-unknown={known ? undefined : ''}
    >
      <i style={known ? { width: `${share}%` } : undefined} />
    </div>
  );
}

export function Stat({ value, label }: { value: ReactNode; label: string }) {
  return (
    <div className="sui-stat">
      <b>{value}</b>
      <span>{label}</span>
    </div>
  );
}

/** The same name always gets the same color, so a list is told apart at a glance. */
const tint = (name: string) => Array.from(name).reduce((sum, c) => (sum * 31 + c.charCodeAt(0)) % 997, 7) % 6;

/** Without a picture it shows the first letter of the name on a color of its own. */
export function Avatar({ name, src, size = 44 }: { name: string; src?: string; size?: number }) {
  return (
    <span
      className="sui-avatar"
      aria-hidden="true"
      data-tint={src ? undefined : tint(name)}
      style={{ width: size, height: size, fontSize: size * 0.4 }}
    >
      {src ? <img src={src} alt="" /> : (Array.from(name)[0] ?? '?').toUpperCase()}
    </span>
  );
}

/** Recent photos beside a name. Never on a page that opens outside the home network. */
export function PhotoStrip({ photos }: { photos: readonly string[] }) {
  return (
    <div className="sui-photos" aria-hidden="true">
      {photos.map((src, index) => (
        <img key={index} src={src} alt="" loading="lazy" />
      ))}
    </div>
  );
}

/** What happened, what the program is doing, and what the owner can do, if anything. */
export function Notice({
  tone,
  icon = 'triangle-alert',
  title,
  children,
  actions,
}: {
  tone?: Tone;
  icon?: IconName;
  title: string;
  children?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="sui-notice" data-tone={tone} role={tone === 'bad' ? 'alert' : 'status'}>
      <span className="sui-notice-mark">
        <Icon name={icon} />
      </span>
      <div className="sui-notice-body">
        <b>{title}</b>
        {children && <p>{children}</p>}
        {actions && <div className="sui-notice-actions">{actions}</div>}
      </div>
    </div>
  );
}

export function Empty({
  icon,
  title,
  children,
}: {
  icon: IconName;
  title: string;
  children?: ReactNode;
}) {
  return (
    <div className="sui-empty">
      <Icon name={icon} />
      <h2>{title}</h2>
      {children}
    </div>
  );
}

/** A place holder while something loads. */
export function Skeleton({ label = '불러오는 중', height = 80 }) {
  return <div className="sui-skeleton" role="status" aria-label={label} style={{ height }} />;
}
