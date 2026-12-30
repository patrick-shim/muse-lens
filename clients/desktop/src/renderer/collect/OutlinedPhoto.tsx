import { useEffect, useRef, useState } from 'react';
import type { Outline } from '../../shared/view';
import { say } from '../../shared/words/say';

/** Which part stays in view when nothing is known about the person: rather the upper. */
const USUAL = { x: 0.5, y: 0.25 };
/** Room above the head, as a share of the place. */
const ABOVE = 0.06;

type Size = { width: number; height: number };

/** Where a photo begins so that the person stays in view. One that is too large keeps the head. */
export function placed(photo: Size, place: Size, outline?: Outline) {
  const scale = Math.max(place.width / photo.width, place.height / photo.height);
  const width = photo.width * scale;
  const height = photo.height * scale;
  const [x, y, w, h] = outline ?? [0, 0, 0, 0];
  const within = (at: number, spare: number) => Math.min(0, Math.max(-spare, at));
  const spare = { x: width - place.width, y: height - place.height };
  const head = place.height * ABOVE - y * height;
  return {
    width,
    height,
    left: outline ? within(place.width / 2 - (x + w / 2) * width, spare.x) : -spare.x * USUAL.x,
    top: !outline
      ? -spare.y * USUAL.y
      : within(h * height > place.height * (1 - 2 * ABOVE) ? head : place.height / 2 - (y + h / 2) * height, spare.y),
  };
}

/** A photo that fills its place, with the line around the person where the check saw one. */
export function OutlinedPhoto({ src, outline, person }: { src: string; outline?: Outline; person?: number }) {
  const place = useRef<HTMLDivElement>(null);
  const [photo, setPhoto] = useState<Size>();
  const [room, setRoom] = useState<Size>();
  useEffect(() => {
    const box = place.current;
    if (!box) return;
    const seen = new ResizeObserver(() => setRoom({ width: box.clientWidth, height: box.clientHeight }));
    seen.observe(box);
    return () => seen.disconnect();
  }, []);
  const at = photo && room && placed(photo, room, outline);
  let line: { left: number; top: number; width: number; height: number } | undefined;
  if (outline && at && room) {
    const inside = (value: number, most: number) => Math.min(most - 6, Math.max(6, value));
    const [x, y, w, h] = outline;
    const left = inside(at.left + x * at.width, room.width);
    const top = inside(at.top + y * at.height, room.height);
    line = {
      left,
      top,
      width: inside(at.left + (x + w) * at.width, room.width) - left,
      height: inside(at.top + (y + h) * at.height, room.height) - top,
    };
    // Outside of what is in view.
    if (line.width < 20 || line.height < 20) line = undefined;
  }
  const words = person === undefined ? undefined : <b>{say('Person {share}%', { share: Math.round(person * 100) })}</b>;
  return (
    <div className="outlined" ref={place}>
      <img
        src={src}
        alt=""
        style={at ? { left: at.left, top: at.top, width: at.width, height: at.height } : { visibility: 'hidden' }}
        onLoad={({ currentTarget: { naturalWidth: width, naturalHeight: height } }) => width && height && setPhoto({ width, height })}
      />
      {line ? <span style={line}>{words}</span> : words}
    </div>
  );
}
