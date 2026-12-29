// Photos nobody took: every one has other bytes, and says in a comment whether the stand-in for
// the person check shall see a person. A PNG needs no tool to be drawn.
import { createHash } from 'node:crypto';
import { crc32, deflateSync } from 'node:zlib';

function part(name, body) {
  const bytes = Buffer.alloc(body.length + 12);
  bytes.writeUInt32BE(body.length);
  bytes.write(name, 4, 'latin1');
  body.copy(bytes, 8);
  bytes.writeUInt32BE(crc32(bytes.subarray(4, body.length + 8)), body.length + 8);
  return bytes;
}

/** So high is a photo of this width. */
export const tall = (width) => Math.round((width * 4) / 3);
/** A small number for each color, as the bytes of a photo name it. */
const COLORS = Buffer.from(Array.from({ length: 256 }, (_, i) => [i, (i * 2) & 255, (i * 3) & 255]).flat());

/** Always the same file for the same `id`, `kind` ('person', 'none' or 'unsure') and `width`. */
export function draw(id, kind, width) {
  const seed = createHash('sha256').update(id).digest();
  const height = tall(width);
  const block = width / 8;
  const pixels = Buffer.alloc((width + 1) * height);
  for (let y = 0, at = 0; y < height; y++) {
    at++;
    const row = Math.floor(y / block) * 8;
    for (let x = 0; x < width; x++) pixels[at++] = seed[(row + Math.floor(x / block)) % 32] + (((x + y) * 60) / width);
  }
  const head = Buffer.from([0, 0, 0, 0, 0, 0, 0, 0, 8, 3, 0, 0, 0]);
  head.writeUInt32BE(width);
  head.writeUInt32BE(height, 4);
  return Buffer.concat([
    Buffer.from('89504e470d0a1a0a', 'hex'),
    part('IHDR', head),
    // Near the start: the stand-in for the person check does not look far.
    part('tEXt', Buffer.from(`Comment\0KIND:${kind};${id}`, 'latin1')),
    part('PLTE', COLORS),
    part('IDAT', deflateSync(pixels, { level: 1 })),
    part('IEND', Buffer.alloc(0)),
  ]);
}
