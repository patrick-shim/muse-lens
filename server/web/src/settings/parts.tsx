// What the groups of settings are built of.
import { useId, useState, type ReactNode } from 'react';
import { Button, Icon } from 'muselens-ui';
import { say } from '../words/say';

/** What few need, one step deeper on the same page. */
export function Finer({ title = say('Finer settings'), note, children }: { title?: string; note?: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <div className="set-finer" data-open={open ? '' : undefined}>
      <Button tone="quiet" aria-expanded={open} aria-controls={id} onClick={() => setOpen(!open)}>
        <Icon name="chevron-right" />
        {title}
        {note && <span className="sui-small sui-muted">{note}</span>}
      </Button>
      <div id={id} hidden={!open}>
        {open && children}
      </div>
    </div>
  );
}
