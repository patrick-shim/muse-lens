/** What the end of the engine is worth: its own result, or that it cannot be trusted. */
import type { Catalog, Result } from '../base/protocol';
import { failure } from './frames';
import type { Invocation } from './invocation';
import { campaigns } from './types';

export function settlement(
  invocation: Invocation,
  exitCode: number,
): { final: Result | null; published: Catalog | null } {
  const received = invocation.result;
  let final = received;
  let published: Catalog | null = null;
  if (invocation.invalid || !invocation.ended)
    final = failure('The client connection failed validation. Recovery state was preserved.');
  else if (received === null)
    final = failure(
      invocation.stopped
        ? 'Stopped. Resume to reconcile unfinished work.'
        : 'The client exited without a final result. Recovery state was preserved.',
      invocation.stopped ? 'paused' : 'engine_ended',
    );
  else if (exitCode !== 0 && received.ok)
    final = failure('The client did not exit cleanly. Recovery state was preserved.');
  if (
    !invocation.invalid &&
    invocation.ended &&
    received !== null &&
    invocation.mode === 'profiles'
  ) {
    const value = invocation.catalog;
    if (received.ok) {
      if (
        exitCode !== 0 ||
        value === null ||
        Object.keys(received.summary).length !== 1 ||
        received.summary['profiles'] !== value.profiles.length
      ) {
        invocation.invalid = true;
        final = failure('The profile list failed validation. Recovery state was preserved.');
      } else published = value;
    } else if (value !== null) {
      const unavailable =
        value.profiles.length === 0 &&
        !value.can_save_current &&
        (value.recovery === null || value.recovery.disposition === 'needs_attention') &&
        value.saved_runs.every((saved) => saved.disposition === 'needs_attention');
      if (exitCode === 1 && unavailable) published = value;
      else {
        invocation.invalid = true;
        final = failure('The profile list failed validation. Recovery state was preserved.');
      }
    }
  }
  // A run that was done before the word to stop reached it is done.
  if (invocation.stopped && final?.ok && !campaigns(invocation.mode))
    final = failure('Stopped. Resume to reconcile unfinished work.', 'paused');
  return { final, published };
}
