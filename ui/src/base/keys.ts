import type { KeyboardEvent } from 'react';

/**
 * Arrow keys in a group of radio buttons: choose the neighbor and move the focus to it.
 * Only the chosen button is in the tab order.
 */
export function radioKeys<T>(values: readonly T[], value: T, onChange: (next: T) => void) {
  return (event: KeyboardEvent<HTMLElement>) => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    const at = values.indexOf(value);
    const to =
      event.key === 'Home'
        ? 0
        : event.key === 'End'
          ? values.length - 1
          : step === undefined
            ? undefined
            : (at + step + values.length) % values.length;
    if (to === undefined) return;
    event.preventDefault();
    const next = values[to];
    if (next === undefined) return;
    onChange(next);
    event.currentTarget.querySelectorAll<HTMLElement>('[role="radio"]')[to]?.focus();
  };
}
