// The ticker below the menu. The readings come by themselves, so only the ticker is drawn again.
import { Ticker } from '../../../../../ui/src';
import { tickerItems } from '../../shared/ticker';
import type { AppView } from '../../shared/view';
import { useMachine } from './hooks';
import { say } from '../../shared/words/say';

export function MachineTicker({ view }: { view: AppView }) {
  const reading = useMachine();
  return <Ticker label={say('State of the computer and of collecting')} items={tickerItems(view, reading)} />;
}
