// The kit's own words, in the five languages: what the frame, the
// navigation, the questions and the errors say. An application's words are
// its own set (defineMessages).

import { defineMessages } from '../i18n';
import { en, type KitMessageKey } from './en';
import { ja } from './ja';
import { ko } from './ko';
import { zhCN } from './zh-CN';
import { zhTW } from './zh-TW';

export type { KitMessageKey };

export const kitMessages = defineMessages({ en, 'zh-CN': zhCN, 'zh-TW': zhTW, ja, ko });

/** The kit's translator in the language shown. */
export const useKitText = kitMessages.useMessages;
