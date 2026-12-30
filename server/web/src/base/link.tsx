// Links between the screens. They are links of the browser, so that a middle click opens
// another tab, and a plain click changes the screen without loading the page anew.
import type { AnchorHTMLAttributes, MouseEvent } from 'react';
import { ButtonLink } from 'muselens-ui';
import { go } from './place';

const plain = ({ button, metaKey, ctrlKey, shiftKey, altKey }: MouseEvent) => button === 0 && !metaKey && !ctrlKey && !shiftKey && !altKey;

type LinkProps = AnchorHTMLAttributes<HTMLAnchorElement> & { href: string; /** Takes the place of the present step. */ replace?: boolean };
const leads = ({ href, replace = false, onClick }: Pick<LinkProps, 'href' | 'replace' | 'onClick'>) => (event: MouseEvent<HTMLAnchorElement>) => {
  onClick?.(event);
  if (event.defaultPrevented || !plain(event)) return;
  event.preventDefault();
  go(href, { replace });
};

export function Link({ href, replace, onClick, ...props }: LinkProps) {
  return <a {...props} href={href} onClick={leads({ href, ...(replace && { replace }), ...(onClick && { onClick }) })} />;
}

/** The same, and looks like a button. */
export function GoButton({ href, ...props }: Omit<Parameters<typeof ButtonLink>[0], 'href' | 'onClick'> & { href: string }) {
  return <ButtonLink {...props} href={href} onClick={leads({ href })} />;
}
