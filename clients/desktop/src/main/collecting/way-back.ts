// A setting that counts for all computers is changed by one press or a slip of the hand. What was
// changed is told with the way back.
import { PHOTO_CHOICES, SPEEDS, hoursNote } from '../../shared/presentation';
import type { AppView, Command } from '../../shared/view';
import type { Library } from '../server/library';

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
      const before = choice.choice === command.choice ? '' : ` 바꾸기 전은 ‘${labelIn(PHOTO_CHOICES, choice.choice)}’입니다.`;
      return {
        words: `받을 사진의 기준을 바꿨습니다. 다음에 시작하는 수집부터 ‘${now}’${moved ? '에서 새로 정한 선' : ''} 기준으로 받습니다.${before}`,
        // The line counts only for the choice that it belongs to.
        command: { type: 'photo-choice', choice: choice.choice, ...(moved && choice.choice === 'any_trace' ? { from: any_trace_from } : {}) },
        ...(moved && choice.choice !== 'any_trace' ? { done: `‘${labelIn(PHOTO_CHOICES, choice.choice)}’으로 되돌렸습니다. ‘${now}’의 선은 새로 정한 곳에 있습니다.` } : {}),
      };
    }
    case 'speed':
      if (!speed || speed.speed === command.speed) return undefined;
      return {
        words: `하루 한도를 ‘${labelIn(SPEEDS, command.speed)}’로 바꿨습니다. 바꾸기 전은 ‘${labelIn(SPEEDS, speed.speed)}’입니다.`,
        command: { type: 'speed', speed: speed.speed },
      };
    case 'hours': {
      const before = speed?.hours;
      if (!before) return undefined;
      const now = { ...before, on: command.on, windows: command.windows ?? before.windows };
      if (now.on === before.on && same(now.windows, before.windows)) return undefined;
      return {
        words: `받는 시간을 바꿨습니다. ${hoursNote(now)}`,
        command: { type: 'hours', on: before.on, windows: before.windows },
      };
    }
    default:
      return undefined;
  }
}

/** Whether this request is that way back. */
export const goesBack = (command: Command, undo: AppView['undo']): undo is WayBack => undo !== undefined && same(command, undo.command);
