import { useEffect, useId, useRef, type ReactNode } from 'react';
import { IconButton } from './controls';
import { Icon, type IconName } from '../base/icons';
import { PRODUCT_NAME } from '../base/product';
import { say } from '../words/say';

export type NavItem<T extends string> = {
  id: T;
  label: string;
  icon: IconName;
  /** The keys that open it, shown on hover. */
  keys?: string | undefined;
  /** Things that wait for the owner. */
  waiting?: number | undefined;
};

/** The two parts of the name, MuseLens, as they are drawn. */
const [first = '', second = ''] = PRODUCT_NAME.split(/(?<=[a-z])(?=[A-Z])/);

/**
 * The bar both programs share. On a phone the menu moves to the bottom. `window` leaves
 * room for the window buttons of a desktop app and makes the bar move the window.
 */
export function AppBar<T extends string>({
  logo,
  under,
  items,
  current,
  onSelect,
  window,
  children,
}: {
  logo?: string;
  /** The line under the name: which of the two programs this is, or its version. */
  under?: ReactNode;
  items: readonly NavItem<T>[];
  current: T;
  onSelect: (id: T) => void;
  window?: 'mac' | 'windows';
  children?: ReactNode;
}) {
  return (
    <header className="sui-appbar" data-window={window}>
      <div className="sui-brand">
        {logo && <img src={logo} alt="" />}
        <div>
          <b>
            {first}
            <i>{second}</i>
          </b>
          {under}
        </div>
      </div>
      <nav className="sui-nav" aria-label={say('Menu')}>
        {items.map((item) => (
          <button
            key={item.id}
            type="button"
            aria-current={item.id === current ? 'page' : undefined}
            title={item.keys}
            onClick={() => onSelect(item.id)}
          >
            <Icon name={item.icon} />
            {item.label}
            {item.waiting ? <em>{item.waiting}</em> : null}
          </button>
        ))}
      </nav>
      <div className="sui-appbar-end">{children}</div>
    </header>
  );
}

export function Page({ children }: { children: ReactNode }) {
  return <main className="sui-page">{children}</main>;
}

export function PageHead({
  title,
  name,
  lead,
  before,
  children,
}: {
  title: string;
  /** The name that `title` begins with, in the colors of names. */
  name?: string | undefined;
  lead?: ReactNode;
  before?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="sui-head">
      {before}
      <div className="sui-head-text">
        <h1 title={title}>
          {name && title.startsWith(name) ? (
            <>
              <span className="sui-name">{name}</span>
              {title.slice(name.length)}
            </>
          ) : (
            title
          )}
        </h1>
        {lead && <p>{lead}</p>}
      </div>
      {children && <div className="sui-head-actions">{children}</div>}
    </div>
  );
}

/** One setting: its words on the left, its control on the right. */
export function SettingRow({
  title,
  note,
  children,
}: {
  title: string;
  note?: string;
  children: ReactNode;
}) {
  return (
    <div className="sui-setting">
      <div>
        {title}
        {note && <div className="sui-small sui-muted">{note}</div>}
      </div>
      {children}
    </div>
  );
}

/**
 * A question or a form over the page. Escape and a click outside close it, and the focus
 * returns to where it was. Keep it mounted and change `open`. `sheet` is the side panel
 * that becomes a bottom sheet on a phone.
 */
export function Dialog({
  open,
  title,
  onClose,
  sheet = false,
  footer,
  children,
}: {
  open: boolean;
  title: string;
  onClose: () => void;
  sheet?: boolean;
  footer?: ReactNode;
  children: ReactNode;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const pressedOutside = useRef(false);
  const wanted = useRef(open);
  wanted.current = open;
  const titleId = useId();
  useEffect(() => {
    const element = dialog.current;
    if (!element) return;
    if (open && !element.open) {
      element.showModal();
      // The browser takes the first thing in it, which closes it. A field that asked for the
      // focus was drawn while nothing in here could have it.
      element.querySelector<HTMLElement>('[data-first]')?.focus();
    }
    else if (!open && element.open) element.close();
  }, [open]);
  return (
    <dialog
      ref={dialog}
      className="sui-dialog"
      data-sheet={sheet ? '' : undefined}
      aria-labelledby={titleId}
      onCancel={(event) => {
        // The owner of `open` decides.
        event.preventDefault();
        onClose();
      }}
      onClose={(event) => {
        // This is told a moment after the closing. If the dialog was opened again in that
        // moment, it is about the earlier closing and must not close the new one.
        if (event.currentTarget.open) return;
        // The browser closes by itself on a second Escape. If the owner of `open` keeps
        // it open, for example while saving, it opens again.
        if (!wanted.current) return;
        onClose();
        setTimeout(() => {
          const element = dialog.current;
          if (wanted.current && element?.isConnected && !element.open) element.showModal();
        });
      }}
      onPointerDown={(event) => {
        pressedOutside.current = event.target === event.currentTarget;
      }}
      onClick={(event) => {
        if (pressedOutside.current && event.target === event.currentTarget) onClose();
      }}
    >
      {open && (
        <>
          <div className="sui-dialog-head">
            <h2 id={titleId}>{title}</h2>
            <IconButton icon="x" label={say('Close')} onClick={onClose} />
          </div>
          <div className="sui-dialog-body">{children}</div>
          {footer && <div className="sui-dialog-foot">{footer}</div>}
        </>
      )}
    </dialog>
  );
}
