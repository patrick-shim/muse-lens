// A setting that counts for all computers is changed by one press or a slip of the hand. What was
// changed is told with the way back.
import { PHOTO_CHOICES, SPEEDS, byDay, hoursNote } from '../../shared/presentation';
import type { AppView, Command } from '../../shared/view';
import type { Library } from '../server/library';
import { say } from '../../shared/words/say';

type WayBack = NonNullable<AppView['undo']>;
type Known = Pick<Library, 'choice' | 'speed'>;

const labelIn = (all: readonly { value: string; label: string }[], value: string) => all.find((one) => one.value === value)?.label ?? value;
const same = (one: unknown, other: unknown) => JSON.stringify(one) === JSON.stringify(other);

/** What to say after this change, and what takes it back. Look before it is made. Nothing where it changes nothing. */
export function wayBack(command: Command, { choice, speed }: Known): WayBack | undefined {
  switch (command.type) {
    case 'photo-choice': {
      if (!choice) return undefined;
      const { any_trace_from } = choice;
      const moved = command.from !== undefined && command.from !== any_trace_from;
      if (choice.choice === command.choice && !moved) return undefined;
      const now = labelIn(PHOTO_CHOICES, command.choice);
      const before = choice.choice === command.choice ? '' : say(' Before, it was ‘{choice}’.', { choice: labelIn(PHOTO_CHOICES, choice.choice) });
      return {
        words: say('The photos to collect were changed. From the next collection on, ‘{choice}’{line} counts.{before}', { choice: now, line: moved ? say(' with the new line') : '', before }),
        // The line counts only for the choice that it belongs to.
        command: { type: 'photo-choice', choice: choice.choice, ...(moved && choice.choice === 'any_trace' ? { from: any_trace_from } : {}) },
        ...(moved && choice.choice !== 'any_trace' ? { done: say('It is ‘{choice}’ again. The line of ‘{other}’ stays where you set it.', { choice: labelIn(PHOTO_CHOICES, choice.choice), other: now }) } : {}),
      };
    }
    case 'speed':
      if (!speed || speed.speed === command.speed) return undefined;
      return {
        words: say('The limit for a day is now ‘{speed}’. Before, it was ‘{before}’.', { speed: labelIn(SPEEDS, command.speed), before: labelIn(SPEEDS, speed.speed) }),
        command: { type: 'speed', speed: speed.speed },
      };
    case 'hours': {
      const before = speed?.hours;
      if (!before) return undefined;
      const { zone, free_until } = before;
      const now = { on: true, windows: byDay({ on: command.on, windows: command.windows ?? before.windows }), ...(zone ? { zone } : {}), ...(free_until ? { free_until } : {}) };
      if (before.on && same(now.windows, before.windows)) return undefined;
      return {
        words: say('The collecting hours were changed. {hours}', { hours: hoursNote(now) }),
        command: { type: 'hours', on: before.on, windows: before.windows },
      };
    }
    default:
      return undefined;
  }
}

/** Whether this request is that way back. */
export const goesBack = (command: Command, undo: AppView['undo']): undo is WayBack => undo !== undefined && same(command, undo.command);
