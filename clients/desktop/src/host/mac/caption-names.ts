// By these names launchd and its folder know the program that writes captions. The engine
// renames both when it moves the data folder (`engine/src/former`), so before that the former
// ones count. They go together with `src/main/upkeep/former.ts`.
import { basename } from 'node:path';
import { macProgram } from '../base/programs';

const now = { label: 'kr.co.neostation.MuseLens.captions', program: macProgram('captions') };
const before = { label: 'kr.co.neostation.InstagramScrapper.captions', program: 'scrapper-captions' };

export const captionNames = (dataFolder: string) => (basename(dataFolder) === 'InstagramScrapper' ? before : now);
