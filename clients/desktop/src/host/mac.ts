import { hostOf } from './host';
import { mac } from './mac/system';

export const host = hostOf(mac);
