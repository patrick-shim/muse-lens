// A server with a key that it made itself, as a real one does. The key lives as long as the test.
import { createHash, createSign, generateKeyPairSync } from 'node:crypto';

const der = (tag, ...parts) => {
  const body = Buffer.concat(parts);
  const length = body.length < 128 ? [body.length] : body.length < 256 ? [0x81, body.length] : [0x82, body.length >> 8, body.length & 255];
  return Buffer.concat([Buffer.from([tag, ...length]), body]);
};
const list = (...parts) => der(0x30, ...parts);
const ECDSA_SHA256 = list(Buffer.from('06082a8648ce3d040302', 'hex'));

export function selfSigned() {
  const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
  const key = publicKey.export({ type: 'spki', format: 'der' });
  const name = list(der(0x31, list(Buffer.from('0603550403', 'hex'), der(0x0c, Buffer.from('MuseLens')))));
  const day = (year) => der(0x17, Buffer.from(`${year}0101000000Z`));
  const body = list(der(0xa0, der(0x02, Buffer.from([2]))), der(0x02, Buffer.from([1])), ECDSA_SHA256, name, list(day(20), day(49)), name, key);
  const signed = createSign('sha256').update(body).sign(privateKey);
  const cert = `-----BEGIN CERTIFICATE-----\n${list(body, ECDSA_SHA256, der(0x03, Buffer.from([0]), signed)).toString('base64').replace(/.{64}/g, '$&\n')}\n-----END CERTIFICATE-----\n`;
  return { cert, key: privateKey.export({ type: 'pkcs8', format: 'pem' }), hash: createHash('sha256').update(key).digest('hex') };
}
