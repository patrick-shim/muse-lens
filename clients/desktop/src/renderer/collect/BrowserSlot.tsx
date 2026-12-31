import { useRef } from 'react';
import { useBrowserSlot } from './browser-slot';
import { say } from '../../shared/words/say';

/**
 * The place of the real Instagram page. While the owner uses the page, it is a separate view
 * that the program draws above this element, so its position is reported whenever it changes,
 * and it is cut at the top bar, and at the card that hangs from it. While the app works in the
 * page it is drawn elsewhere, and this shows pictures of it that scroll like everything else.
 */
export function BrowserSlot() {
  const slot = useRef<HTMLDivElement>(null);
  const picture = useRef<HTMLCanvasElement>(null);
  useBrowserSlot(slot, picture);
  return (
    <div ref={slot} className="browser-slot" aria-label={say('Instagram page')}>
      <canvas ref={picture} hidden />
    </div>
  );
}
