// Photos nobody took: every one has other bytes, and says in a comment whether the stand-in for
// the person check shall see a person. A PNG needs no tool to be drawn.
import { createHash } from 'node:crypto';
import { crc32, deflateSync } from 'node:zlib';

const WIDTH = 480;
const HEIGHT = 640;

function part(name, body) {
  const bytes = Buffer.alloc(body.length + 12);
  bytes.writeUInt32BE(body.length);
  bytes.write(name, 4, 'latin1');
  body.copy(bytes, 8);
  bytes.writeUInt32BE(crc32(bytes.subarray(4, body.length + 8)), body.length + 8);
  return bytes;
}

/** Always the same photo for the same `id` and `kind` ('person', 'none' or 'unsure'). */
export function draw(id, kind) {
  const seed = createHash('sha256').update(id).digest();
  const pixels = Buffer.alloc((WIDTH * 3 + 1) * HEIGHT);
  for (let y = 0, at = 0; y < HEIGHT; y++) {
    at++;
    for (let x = 0; x < WIDTH; x++) {
      const block = seed[((y >> 6) * 8 + (x >> 6)) % 32];
      for (let color = 0; color < 3; color++) pixels[at++] = (block * (color + 1) + ((x + y) >> 3)) & 255;
    }
  }
  const head = Buffer.from([0, 0, 0, 0, 0, 0, 0, 0, 8, 2, 0, 0, 0]);
  head.writeUInt32BE(WIDTH);
  head.writeUInt32BE(HEIGHT, 4);
  return Buffer.concat([
    Buffer.from('89504e470d0a1a0a', 'hex'),
    part('IHDR', head),
    part('tEXt', Buffer.from(`Comment\0KIND:${kind};${id}`, 'latin1')),
    part('IDAT', deflateSync(pixels, { level: 1 })),
    part('IEND', Buffer.alloc(0)),
  ]);
}
