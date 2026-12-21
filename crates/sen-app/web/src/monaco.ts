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

/** Monaco takes #rrggbb colours, so its theme is built from the theme's data, not from CSS. */
export function setMonacoTheme(tokens: Record<string, string>) {
  monaco.editor.defineTheme('sen', {
    base: tokens.sky && isDark(tokens.paper) ? 'vs-dark' : 'vs',
    inherit: true,
    rules: [],
    colors: {
      'editor.background': tokens.paper,
      'editor.foreground': tokens.ink,
      'editor.selectionBackground': '#A6CEF7',
      // Also while a button outside the code has the focus.
      'editor.inactiveSelectionBackground': '#C3DDF6',
      'editorLineNumber.foreground': tokens.ln,
      'editorLineNumber.activeForeground': tokens.ink,
    },
  });
  monaco.editor.setTheme('sen');
}

function isDark(hex: string): boolean {
  const n = parseInt(hex.slice(1), 16);
  return ((n >> 16) & 255) * 0.299 + ((n >> 8) & 255) * 0.587 + (n & 255) * 0.114 < 128;
}

export { monaco };
