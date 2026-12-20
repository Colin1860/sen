// Monaco as a read-only viewer: the base editor, one worker, and only the tokenizers we need.
import * as monaco from 'monaco-editor/editor/editor.api';
import EditorWorker from 'monaco-editor/editor/editor.worker?worker';
import 'monaco-editor/languages/definitions/rust/register';
import 'monaco-editor/languages/definitions/python/register';
import 'monaco-editor/languages/definitions/yaml/register';
import 'monaco-editor/languages/definitions/shell/register';
import 'monaco-editor/languages/definitions/markdown/register';
import 'monaco-editor/languages/definitions/ini/register';

(self as unknown as { MonacoEnvironment: monaco.Environment }).MonacoEnvironment = {
  getWorker: () => new EditorWorker(),
};

export function languageOf(path: string): string {
  const ext = path.split('.').pop()?.toLowerCase() ?? '';
  const byExt: Record<string, string> = {
    rs: 'rust', py: 'python', yml: 'yaml', yaml: 'yaml', sh: 'shell', bash: 'shell',
    md: 'markdown', toml: 'ini', lock: 'ini', ini: 'ini', cfg: 'ini',
  };
  return byExt[ext] ?? 'plaintext';
}

let themed = false;

/** Monaco wants hex colours, so the theme is built once from the CSS tokens. */
export function ensureTheme() {
  if (themed) return;
  const css = getComputedStyle(document.documentElement);
  // Monaco only takes #rrggbb; the CSS minifier may have shortened tokens to #rgb.
  const v = (name: string) => {
    const c = css.getPropertyValue(name).trim();
    return /^#[0-9a-f]{3}$/i.test(c) ? `#${[...c.slice(1)].map((d) => d + d).join('')}` : c;
  };
  monaco.editor.defineTheme('sen', {
    base: 'vs',
    inherit: true,
    rules: [],
    colors: {
      'editor.background': v('--code'),
      'editor.foreground': v('--ink'),
      'editorLineNumber.foreground': v('--ink-soft'),
      'editorLineNumber.activeForeground': v('--ink'),
    },
  });
  themed = true;
}

export { monaco };
