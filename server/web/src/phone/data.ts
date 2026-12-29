// Which phones are notified, and turning that on and off for this one.
import { useCallback, useEffect, useState } from 'react';
import { requestProblem } from 'muselens-ui';
import type { Phone, Phones } from '../../../generated/web-v1';
import { change, get, isProblem } from '../base/api';
import { useAgain } from '../base/reading';
import { ability, ownId, ownName, subscribe, unsubscribe } from './browser';

export function usePhones() {
  const [known, setKnown] = useState<Phones>();
  const [own, setOwn] = useState<string>();
  const [can, setCan] = useState(ability);
  const [busy, setBusy] = useState(false);
  const [told, setTold] = useState<{ text: string; bad: boolean }>();

  const read = useCallback(async () => {
    try {
      const phones = await get<Phones>('/web/v1/phones');
      setOwn(await ownId().catch(() => undefined));
      setKnown(phones);
    } catch (error) {
      if (!isProblem(error)) throw error;
    }
  }, []);
  useEffect(() => void read(), [read]);
  useAgain(!known, () => void read());

  const doing = async (what: () => Promise<string>) => {
    setBusy(true);
    setTold(undefined);
    try {
      setTold({ text: await what(), bad: false });
    } catch (error) {
      // A browser says in its own words why it does not allow them.
      const text = isProblem(error) ? requestProblem(error.code).title : '이 브라우저가 알림을 켜지 못했습니다. 잠시 뒤 다시 해 주세요.';
      setTold({ text, bad: true });
    } finally {
      setBusy(false);
      void read();
    }
  };
  const add = (key: string) =>
    doing(async () => {
      const subscribed = await subscribe(key);
      setCan(ability());
      if (subscribed === 'denied') return '알림을 허용하지 않아 켜지 않았습니다.';
      await change<Phones>('POST', '/web/v1/phones', { name: ownName(), ...subscribed });
      return '이 기기로 알려 드립니다. 시험 알림을 보내 확인해 보세요.';
    });
  const attempt = (phone: Phone) =>
    doing(async () => {
      await change<Phones>('POST', `/web/v1/phones/${phone.id}/try`, {});
      return `${phone.name}(으)로 시험 알림을 보냈습니다.`;
    });
  const remove = (phone: Phone) =>
    doing(async () => {
      await change<Phones>('POST', `/web/v1/phones/${phone.id}/remove`, {});
      if (phone.id === own) await unsubscribe().catch(() => undefined);
      return `${phone.name}에는 더 알리지 않습니다.`;
    });
  return { known, own, can, busy, told, add, attempt, remove };
}
