import { hostname } from 'node:os';

/** What the system calls this computer. The server shows it as its name, and the owner may choose another when it connects. */
export const COMPUTER = hostname().replace(/\.local$/, '').slice(0, 64);
