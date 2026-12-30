// What must never get into the repository, by the name of a file or by what is in it. tidy.mjs asks,
// and guard.mjs before a commit and a push. No name of a person or a home stands here: those are in
// a list outside of the repository, see guard.mjs.
import { createHash } from 'node:crypto';

/** Settings, keys, certificates, databases, dumps, records, profiles of browsers, archives (the zips of keep-code.sh hold passwords), and what an editor or a system leaves. */
const FILES = new RegExp(
  [
    String.raw`(^|/)\.env(\.(?!example$)[^/]*)?$|\.env$|_secrets\b[^/]*$|(^|/)(secrets|backups|\.ssh|\.aws|\.gnupg|\.kube|\.docker|\.idea|\.vscode)/`,
    String.raw`\.(pem|key|p8|p12|pfx|jks|kdbx?|ppk|asc|gpg|crt|cer|der|csr|keychain(-db)?|mobileprovision|dsn)$`,
    String.raw`\.(db|sqlite3?|dump|pgdump|bak|backup|sql\.gz|har|log|pcap)([-.](wal|shm|journal))?$|\.db-\w+$`,
    String.raw`\.(zip|7z|rar|tar|tgz|gz|xz|zst|dmg|pkg|msi|exe|app|asar)$`,
    String.raw`(^|/)(github-token|[\w-]*_dsn|admin_password|server_key|session_secret|token_derivation_secret|id_(rsa|dsa|ecdsa|ed25519)|known_hosts|authorized_keys|\.?pgpass|\.netrc|\.npmrc|credentials(\.json)?|bootstrap\.toml|worker\.json|recovery-keys\.json)$`,
    String.raw`(^|/)(Cookies|Login Data|Local State|Web Data|cookies\.(txt|json|sqlite)|Local Storage|IndexedDB|Session Storage)(/|$)`,
    String.raw`(^|/)(\.DS_Store|Thumbs\.db|\._[^/]*)$`,
  ].join('|'),
  'i',
);

/** What only a secret looks like. */
export const WORDS = [
  [/-----BEGIN (?:[A-Z]+ )*PRIVATE KEY(?: BLOCK)?-----\s*(?:\\?[rn])*[A-Za-z0-9+/]{16}/, 'a private key'],
  [/\bgh[pousr]_[A-Za-z0-9]{36}\b|\bgithub_pat_\w{40}|\bglpat-[\w-]{20}|\bnpm_[A-Za-z0-9]{36}\b|\bhf_[A-Za-z0-9]{34}\b/, 'a key of a place for code'],
  [/\bA(?:KI|SI)A[0-9A-Z]{16}\b|\bAIza[\w-]{35}|\bsk-(?:ant-|proj-)?[\w-]{32}|\bxox[abprs]-[\w-]{20}|hooks\.slack\.com\/services\/T\w+/, 'a key of a cloud'],
  [/\beyJ[\w-]{16,}\.eyJ[\w-]{16,}\.[\w-]{16,}/, 'a signed token'],
  [/\bsessionid["']?\s*[=:]\s*["']?\d{5,}(?:%3A|:)\w+|# (?:Netscape )?HTTP Cookie File/, 'a sign-in of a browser'],
];

/** A commit of the private repository names its conversation, a file never does, nor anything public. */
export const CONVERSATION = /\bclaude\.ai\/(?:code\/(?:session|project)|chat)[/_]\w{8}|\bcmsg_\w{16}/;

/** An address with a password in it. A test, an example or a value put in at run time is none. */
const SIGNED_IN = /\b[a-z][a-z+]*:\/\/[^\s:/@'"`<>{}$]+:([^\s/@'"`<>{}$]{6,})@([\w.-]+)/g;
const INVENTED = /^(?:pass(?:word)?|secret|hidden|example|test|private|changeme|x+|\*+)\w{0,3}$/i;

/** A computer at a home, and the folder of a person. These stand for examples. */
const HOME = /(?<![\d.])(?:10\.\d{1,3}|192\.168|172\.(?:1[6-9]|2\d|3[01]))\.\d{1,3}\.\d{1,3}(?!\.?\d)/g;
const EXAMPLE_HOME = /^(?:192\.168\.(?:0|1|80)\.|10\.0\.0\.|10\.1\.2\.|10\.231\.|172\.1[78]\.|172\.16\.4\.)|\.0\.0$/;
const FOLDER = /(?:\/Users\/|\/home\/|\b[A-Z]:(?:\\{1,2}|\/)Users(?:\\{1,2}|\/))([^\s/\\"'`:,;)<>|*$({\]]+)/g;
const EXAMPLE_FOLDER = /^(?:\w|Public|Shared|Default|runner\w*|user(?:name)?|me|name|you|owner|person|someone|demo|sample|test\w*|example|alice|bob|gildong|hong|홍길동|soak|muselens[\w-]*|\.+|%.*)$/i;
const MAIL = /[\w.+-]+@(?:gmail|naver|daum|hanmail|kakao|icloud|me|outlook|hotmail|yahoo)\.(?:com|net|co\.kr)\b/i;

const text = (bytes) => bytes.toString('utf8');
const isPicture = (bytes) => {
  const start = bytes.subarray(0, 12).toString('latin1');
  return /^(?:\xff\xd8\xff|\x89PNG|GIF8|RIFF[^]{4}WEBP|II\*\0|MM\0\*|\x1aE\xdf\xa3)|^[^]{4}ftyp/.test(start);
};
/** Databases, dumps and archives under another name. */
const isStore = (bytes) => /^(?:SQLite format 3\0|PGDMP|PK\x03\x04|\x1f\x8b|7z\xbc\xaf|\xfd7zXZ|\x28\xb5\x2f\xfd|bplist00)/.test(bytes.subarray(0, 16).toString('latin1')) || /^-- PostgreSQL database dump/m.test(bytes.subarray(0, 400).toString('latin1'));
export const fingerprint = (bytes) => createHash('sha256').update(bytes).digest('hex').slice(0, 16);

/** Why this file may not get in, without repeating what was found. `pictures` holds the
 * fingerprints of the pictures that somebody looked at, `own` the expressions of the list outside. */
export function leaks(name, bytes, { pictures = {}, own = [], places = true } = {}) {
  const wrong = [];
  const say = (what) => wrong.push(`${name} ${what}`);
  if (FILES.test(name)) say('may hold a secret: it must not be in the repository');
  if (isStore(bytes)) say('is a database, a dump or an archive: it must not be in the repository');
  if (isPicture(bytes) && !pictures[fingerprint(bytes)]) say(`is a picture or a film that nobody looked at. When it shows nobody and comes from no profile, put "${fingerprint(bytes)}" into scripts/pictures.json`);
  const all = text(bytes);
  const at = (index) => `${name}:${all.slice(0, index).split('\n').length}`;
  const found = (expression, what) => { const hit = expression.exec(all); if (hit) wrong.push(`${at(hit.index)} holds ${what}`); };
  for (const [expression, what] of WORDS) found(expression, `${what}: take it out, and make a new one if it was real`);
  for (const { 1: password, 2: host, index } of all.matchAll(SIGNED_IN)) if (!INVENTED.test(password) && !/(?:^|\.)(?:invalid|example|test)$|example\.\w+$/.test(host)) wrong.push(`${at(index)} holds an address with a password`);
  // The words of a model hold every word.
  if (!/(^|\/)merges\.txt$/.test(name)) for (const expression of own) found(expression, 'something of the private list');
  if (places) {
    found(CONVERSATION, 'a link to a private conversation');
    for (const { 0: address, index } of all.matchAll(HOME)) if (!EXAMPLE_HOME.test(address)) wrong.push(`${at(index)} holds an address of a home: use 192.168.0.x`);
    for (const { 1: person, index } of all.matchAll(FOLDER)) if (!EXAMPLE_FOLDER.test(person.replace(/\.$/, ''))) wrong.push(`${at(index)} holds the folder of a person: call the person demo`);
    // A license names whoever wrote the program.
    if (!/NOTICES?$|LICENSE/.test(name)) found(MAIL, 'the mail address of a person: use example.com');
  }
  return wrong;
}
