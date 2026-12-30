// What a computer is called. Earlier apps gave the server the name "This Windows PC" or "This Mac",
// which is another computer for everybody else who reads it.
import { say } from './say';

const GIVEN = /^This (Windows PC|PC|Mac|computer)( \d+)?$/i;
const KINDS = { 'windows pc': 'PC', pc: 'PC', mac: 'Mac', computer: undefined };
const kind = (name: string) => {
  const [, given, number = ''] = GIVEN.exec(name.trim()) ?? [];
  return given && `${KINDS[given.toLowerCase() as keyof typeof KINDS] ?? say('Computer')}${number}`;
};

/** Where it is not known whether it is this one. */
export const plainName = (name: string) => kind(name) ?? name;
/** Of one that is certainly not this one. */
export const otherName = (name: string) => {
  const known = kind(name);
  return known ? say('Another {known}', { known }) : name;
};
