// What must never get into the repository, by its name or by what is in it. tidy.mjs asks.

/** Settings, keys, dumps and the zips of keep-code.sh, some of which hold passwords. */
const FILES = /(^|\/)\.env(\.(?!example$)[^/]*)?$|_secrets\b[^/]*$|\.(zip|pem|key|p12|pfx|dump|keychain(-db)?)$|(^|\/)(server|operator)\.env$|(^|\/)(github-token|[\w-]*_dsn|admin_password|session_secret|token_derivation_secret)$/i;
/** A private key, a key of GitHub, or one of a cloud. */
const WORDS = /-----BEGIN (?:[A-Z]+ )*PRIVATE KEY-----\s*\\?n?[A-Za-z0-9+/]{16}|\bgh[pousr]_[A-Za-z0-9]{36}\b|\bgithub_pat_\w{40}|\bAKIA[0-9A-Z]{16}\b/;

/** One line for each of the names, and for each of the texts. What was found is not repeated. */
export const secrets = (names, texts) => [
  ...names.filter((name) => FILES.test(name)).map((name) => `${name} may hold a secret: it must not be in the repository`),
  ...[...texts].filter(([, text]) => WORDS.test(text)).map(([name]) => `${name} holds a key: take it out, and make a new one`),
];
