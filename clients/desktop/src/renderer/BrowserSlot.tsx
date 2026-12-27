import { useEffect, useRef } from 'react';
import type { Viewport } from '../shared/view';
import { bridge } from './bridge';

/**
 * The place of the real Instagram page. The page is a separate view that the program
 * draws above this element, so its position is reported whenever it changes, and it is
 * cut at the top bar, and at the card that hangs from it.
 */
export function BrowserSlot() {
  const slot = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let sent = '';
    let last: Viewport | undefined;
    const report = () => {
      const box = slot.current?.getBoundingClientRect();
      if (!box) return;
      const bar = document.querySelector('.sui-appbar')?.getBoundingClientRect().bottom ?? 0;
      const x = Math.max(0, Math.round(box.x));
      const card = document.querySelector('.version-card:popover-open')?.getBoundingClientRect();
      const top = card && card.right > box.x && card.left < box.right ? card.bottom + 8 : bar;
      const y = Math.max(Math.ceil(top), Math.round(box.y));
      const width = Math.floor(Math.min(box.right, window.innerWidth) - x);
      const height = Math.floor(Math.min(box.bottom, window.innerHeight) - y);
      const next: Viewport | undefined =
        width >= 1 && height >= 1
          ? { x, y, width, height, visible: true }
          : last && { ...last, visible: false };
      if (!next) return;
      const key = JSON.stringify(next);
      if (key === sent) return;
      sent = key;
      last = next;
      // Refused while the window changes its size: ask again with fresh numbers.
      void bridge()
        .viewport(next)
        .then((taken) => {
          if (!taken) sent = '';
        });
    };
    const timer = setInterval(report, 200);
    window.addEventListener('scroll', report, true);
    window.addEventListener('resize', report);
    report();
    return () => {
      clearInterval(timer);
      window.removeEventListener('scroll', report, true);
      window.removeEventListener('resize', report);
      if (last) void bridge().viewport({ ...last, visible: false });
    };
  }, []);
  return <div ref={slot} className="browser-slot" aria-label="인스타그램 화면" />;
}
