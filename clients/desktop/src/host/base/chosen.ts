// What the owner has set for the apps on the server and the host works by. It is asked for each
// time it counts, so a change holds at once. Without a server there is the value of before, and
// at first the default of the list.
import { APP_SETTINGS } from '../../../../../server/generated/app-settings';

export interface Chosen {
  /** Where to look for the Ollama of this computer at the first setup of captions. */
  readonly ollama_address: string;
  /** The model that is offered first when this computer has it. */
  readonly caption_model: string;
  /** The first rest after a limit of Instagram. Each further one is longer by as much. */
  readonly limit_rest_hours: number;
}
export const unchosen: Chosen = {
  ollama_address: APP_SETTINGS.ollama_address.default,
  caption_model: APP_SETTINGS.caption_model.default,
  limit_rest_hours: APP_SETTINGS.limit_rest_hours.default,
};

export const modelName = (s: unknown): s is string => typeof s === 'string' && /^[a-zA-Z0-9._:/-]{1,128}$/.test(s);
/** An address of this computer itself, as an origin. */
export const ownAddress = (s: unknown): s is string => {
  if (typeof s !== 'string' || !URL.canParse(s)) return false;
  const url = new URL(s);
  return ['127.0.0.1', '[::1]'].includes(url.hostname) && url.origin === s;
};
