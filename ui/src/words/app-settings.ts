import { APP_SETTINGS, type AppSettingName } from '../../../server/generated/app-settings';
import korean from '../../../server/crates/language/ko/core.json';
import { translated } from './language';

/** What a setting is called. The list itself has only the English. */
export const settingWords = (name: AppSettingName) => translated(korean, APP_SETTINGS[name].words);
