// The ticker below the menu. The readings come by themselves, so only the ticker is drawn again.
import { useEffect, useState } from 'react';
import { Ticker } from '../../../../ui/src';
import { tickerItems } from '../shared/ticker';
import type { AppView, MachineReading } from '../shared/view';
import { bridge } from './bridge';

export function MachineTicker({ view }: { view: AppView }) {
  const [reading, setReading] = useState<MachineReading>();
  useEffect(() => bridge().onMachine(setReading), []);
  return <Ticker label="컴퓨터와 수집 상태" items={tickerItems(view, reading)} />;
}
