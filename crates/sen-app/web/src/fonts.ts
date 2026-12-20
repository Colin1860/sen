// Only the Latin subsets, as woff2, are bundled. Text in other scripts falls back to system fonts.
import zen400 from '@fontsource/zen-maru-gothic/files/zen-maru-gothic-latin-400-normal.woff2?url';
import zen700 from '@fontsource/zen-maru-gothic/files/zen-maru-gothic-latin-700-normal.woff2?url';
import zenExt400 from '@fontsource/zen-maru-gothic/files/zen-maru-gothic-latin-ext-400-normal.woff2?url';
import zenExt700 from '@fontsource/zen-maru-gothic/files/zen-maru-gothic-latin-ext-700-normal.woff2?url';
import code400 from '@fontsource/m-plus-1-code/files/m-plus-1-code-latin-400-normal.woff2?url';
import code700 from '@fontsource/m-plus-1-code/files/m-plus-1-code-latin-700-normal.woff2?url';
import codeExt400 from '@fontsource/m-plus-1-code/files/m-plus-1-code-latin-ext-400-normal.woff2?url';
import codeExt700 from '@fontsource/m-plus-1-code/files/m-plus-1-code-latin-ext-700-normal.woff2?url';

const LATIN = 'U+0000-00FF, U+0131, U+0152-0153, U+02BB-02BC, U+02C6, U+02DA, U+02DC, U+0304, U+0308, U+0329, U+2000-206F, U+20AC, U+2122, U+2191, U+2193, U+2212, U+2215, U+FEFF, U+FFFD';
const LATIN_EXT = 'U+0100-02BA, U+02BD-02C5, U+02C7-02CC, U+02CE-02D7, U+02DD-02FF, U+0304, U+0308, U+0329, U+1D00-1DBF, U+1E00-1E9F, U+1EF2-1EFF, U+2020, U+20A0-20AB, U+20AD-20C0, U+2113, U+2C60-2C7F, U+A720-A7FF';

const faces: [string, string, string, string][] = [
  ['Zen Maru Gothic', zen400, '400', LATIN],
  ['Zen Maru Gothic', zen700, '700', LATIN],
  ['Zen Maru Gothic', zenExt400, '400', LATIN_EXT],
  ['Zen Maru Gothic', zenExt700, '700', LATIN_EXT],
  ['M PLUS 1 Code', code400, '400', LATIN],
  ['M PLUS 1 Code', code700, '700', LATIN],
  ['M PLUS 1 Code', codeExt400, '400', LATIN_EXT],
  ['M PLUS 1 Code', codeExt700, '700', LATIN_EXT],
];

export function loadFonts(): Promise<unknown> {
  return Promise.all(
    faces.map(([family, url, weight, unicodeRange]) => {
      const f = new FontFace(family, `url(${url}) format('woff2')`, { weight, unicodeRange, display: 'swap' });
      document.fonts.add(f);
      return f.load().catch(() => undefined);
    }),
  );
}
