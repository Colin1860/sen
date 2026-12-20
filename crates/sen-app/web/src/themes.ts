// A theme is only data: colour tokens, three pictures, lantern colours and one closing line.
// Layout, wording of facts and the meaning of diff colours never depend on it. A fourth theme
// is one more entry here.
import meadowHeader from './art/meadow-header.svg?raw';
import meadowCrossing from './art/meadow-crossing.svg?raw';
import meadowClosing from './art/meadow-closing.svg?raw';
import meadowThumb from './art/meadow-thumb.svg?raw';
import trainHeader from './art/train-header.svg?raw';
import trainCrossing from './art/train-crossing.svg?raw';
import trainClosing from './art/train-closing.svg?raw';
import trainThumb from './art/train-thumb.svg?raw';
import bathHeader from './art/bathhouse-header.svg?raw';
import bathCrossing from './art/bathhouse-crossing.svg?raw';
import bathClosing from './art/bathhouse-closing.svg?raw';
import bathThumb from './art/bathhouse-thumb.svg?raw';
import dayThumb from './art/day-thumb.svg?raw';

export type Theme = {
  id: string;
  title: string;
  /** CSS custom properties, without the leading `--`. */
  tokens: Record<string, string>;
  lantern: { unlit: string; rim: string; rope: string; current: string };
  art: { header: string; crossing: string; closing: string; thumb: string };
  /** Shown when everything is read. */
  closing: string;
  /** Says how moved code gets across, for screen readers. */
  crossingLabel: string;
};

export const themes: Theme[] = [
  {
    id: 'meadow',
    title: 'Summer meadow',
    tokens: {
      ground: '#F3F9E9', ink: '#1F3B25', paper: '#FFFFFF', hair: '#A9C886', hair2: '#DDEBCB', hover: '#E2EFCE',
      sub: '#46613F', sub2: '#3A5535', ln: '#4C6444', border: '#7FA266', action: '#2C6B35', tick: '#2C6B35',
      same: '#E9F5E0', add: '#FFF1C1', del: '#FCE4DD', sky: '#84C6EC', ht: '#12324A', hs: '#12324A',
    },
    lantern: { unlit: '#FFFFFF', rim: '#4F86A6', rope: '#3F6F8C', current: '#12324A' },
    art: { header: meadowHeader, crossing: meadowCrossing, closing: meadowClosing, thumb: meadowThumb },
    closing: 'Nothing left but the wind.',
    crossingLabel: 'Susu carries the code along a path.',
  },
  {
    id: 'train',
    title: 'Train over the sea',
    tokens: {
      ground: '#F0F8FA', ink: '#14344C', paper: '#FFFFFF', hair: '#A4C9D4', hair2: '#D6E8ED', hover: '#DDEDF1',
      sub: '#3F5F72', sub2: '#2F5066', ln: '#456274', border: '#6F97A8', action: '#B8432F', tick: '#2B6B52',
      same: '#E7F4EB', add: '#FFF0C8', del: '#FCE4E0', sky: '#A9D6EA', ht: '#14344C', hs: '#14344C',
    },
    lantern: { unlit: '#FFFFFF', rim: '#5E8296', rope: '#5E8296', current: '#B23E2E' },
    art: { header: trainHeader, crossing: trainCrossing, closing: trainClosing, thumb: trainThumb },
    closing: 'Last train home.',
    crossingLabel: 'The code rides on a flat wagon behind the train.',
  },
  {
    id: 'bathhouse',
    title: 'Bathhouse at dusk',
    tokens: {
      ground: '#FCF2DB', ink: '#40191A', paper: '#FFFBF1', hair: '#DDAF62', hair2: '#F0DDB4', hover: '#F7DFB2',
      sub: '#6E3E2C', sub2: '#5F3023', ln: '#745240', border: '#B5793F', action: '#AD2E1E', tick: '#1F6156',
      same: '#E6F1E4', add: '#FFE9B8', del: '#FADDD3', sky: '#2F2857', ht: '#FFF3D6', hs: '#F3D9B0',
    },
    lantern: { unlit: '#4A3F73', rim: '#B79BC0', rope: '#B79BC0', current: '#FFD36B' },
    art: { header: bathHeader, crossing: bathCrossing, closing: bathClosing, thumb: bathThumb },
    closing: 'The bathhouse is quiet.',
    crossingLabel: 'Susu carries the code over a red bridge.',
  },
];

export const LIT = { paper: '#FFC44D', rim: '#E8922E' };
export const followTheDayThumb = dayThumb;

/** 'day' follows the clock; anything else names a theme. */
export type ThemeChoice = 'day' | string;

/** Meadow from 5:00, train from 12:00, bathhouse from 18:00. */
export function byHour(h: number): string {
  return h >= 5 && h < 12 ? 'meadow' : h >= 12 && h < 18 ? 'train' : 'bathhouse';
}

export function resolve(choice: ThemeChoice, now = new Date()): Theme {
  const id = choice === 'day' ? byHour(now.getHours()) : choice;
  return themes.find((t) => t.id === id) ?? themes[1];
}

export function apply(t: Theme) {
  const root = document.documentElement.style;
  for (const [k, v] of Object.entries(t.tokens)) root.setProperty(`--${k}`, v);
}
