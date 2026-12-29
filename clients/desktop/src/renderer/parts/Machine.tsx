// The ticker below the menu. The readings come by themselves, so only the ticker is drawn again.
import { Ticker } from '../../../../../ui/src';
import { tickerItems } from '../../shared/ticker';
import type { AppView } from '../../shared/view';
import { useMachine } from './hooks';

export function MachineTicker({ view }: { view: AppView }) {
  const reading = useMachine();
  return <Ticker label="컴퓨터와 수집 상태" items={tickerItems(view, reading)} />;
}
