// Where the real Instagram page lies, told to the program, and the pictures that come of it.
import { useEffect, type RefObject } from 'react';
import type { Viewport } from '../../shared/view';
import { bridge } from '../parts/bridge';

/** Where the photo of a post lies on that page: at its left. Nothing while the page is not in sight. */
export function photoOnPage(): DOMRect | undefined {
  const page = document.querySelector('.browser-slot')?.getBoundingClientRect();
  if (!page || page.width < 80 || page.height < 60 || page.y + page.height / 2 > window.innerHeight) return undefined;
  return new DOMRect(page.x + page.width * 0.08, page.y + page.height * 0.1, page.width * 0.5, page.height * 0.8);
}

/** Reports the place of `slot`, and draws the pictures of the page on `picture`. */
export function useBrowserSlot(slot: RefObject<HTMLElement | null>, picture: RefObject<HTMLCanvasElement | null>) {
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
          ? { x, y, width, height, visible: true, whole: Math.floor(box.height) }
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
  useEffect(() => {
    let newest = 0;
    return bridge().onPage((jpeg) => {
      const number = ++newest;
      const canvas = picture.current;
      if (!canvas) return;
      if (!jpeg) {
        canvas.hidden = true;
        return;
      }
      void createImageBitmap(new Blob([jpeg], { type: 'image/jpeg' })).then((bitmap) => {
        if (number === newest) {
          canvas.hidden = false;
          [canvas.width, canvas.height] = [bitmap.width, bitmap.height];
          canvas.getContext('2d')?.drawImage(bitmap, 0, 0);
        }
        bitmap.close();
      }, console.error);
    });
  }, []);
}
