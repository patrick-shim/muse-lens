import shared from '../../../../../ui/src/words/ko.json';
import { phrases } from '../../../../../ui/src/words/language';
import korean from './ko.json';

/** The words of the app, with those of the parts that it shares with the pages of the server. */
export const say = phrases({ ...shared, ...korean });
