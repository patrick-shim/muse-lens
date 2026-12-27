import { hostOf } from './host';
import { windows } from './windows/system';

export const host = hostOf(windows);
