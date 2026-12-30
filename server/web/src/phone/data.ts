// Which phones are notified, and turning that on and off for this one.
import { useCallback, useEffect, useState } from 'react';
import { requestProblem } from 'muselens-ui';
import type { Phone, Phones } from '../../../generated/web-v1';
import { change, get, isProblem } from '../base/api';
import { useAgain } from '../base/reading';
import { ability, ownId, ownName, subscribe, unsubscribe } from './browser';
import { say } from '../words/say';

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
      const text = isProblem(error) ? requestProblem(error.code).title : say('This browser could not turn on notifications. Try again in a moment.');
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
      if (subscribed === 'denied') return say('Notifications were not allowed, so they stay off.');
      await change<Phones>('POST', '/web/v1/phones', { name: ownName(), ...subscribed });
      return say('This device is notified now. Send a test to see it.');
    });
  const attempt = (phone: Phone) =>
    doing(async () => {
      await change<Phones>('POST', `/web/v1/phones/${phone.id}/try`, {});
      return say('A test was sent to {name}.', { name: phone.name });
    });
  const remove = (phone: Phone) =>
    doing(async () => {
      await change<Phones>('POST', `/web/v1/phones/${phone.id}/remove`, {});
      if (phone.id === own) await unsubscribe().catch(() => undefined);
      return say('{name} is not notified any more.', { name: phone.name });
    });
  return { known, own, can, busy, told, add, attempt, remove };
}
