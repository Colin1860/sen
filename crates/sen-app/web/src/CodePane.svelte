<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { ensureTheme, languageOf, monaco } from './monaco';
  import type { Lines } from './api';

  type Props = {
    path: string;
    text: string;
    /** File line number of the first line of `text`. */
    firstLine: number;
    /** File line numbers to highlight. */
    highlights: Lines[];
    tone: 'removed' | 'added' | 'moved';
  };
  let { path, text, firstLine, highlights, tone }: Props = $props();

  let host: HTMLDivElement;
  let editor: monaco.editor.IStandaloneCodeEditor | undefined;
  let decorations: monaco.editor.IEditorDecorationsCollection | undefined;

  onMount(() => {
    ensureTheme();
    editor = monaco.editor.create(host, {
      value: text,
      language: languageOf(path),
      theme: 'sen',
      readOnly: true,
      domReadOnly: true,
      minimap: { enabled: false },
      scrollBeyondLastLine: false,
      lineNumbers: (n: number) => String(n + firstLine - 1),
      fontFamily: getComputedStyle(document.documentElement).getPropertyValue('--font-code'),
      fontSize: 13.5,
      lineHeight: 24,
      renderLineHighlight: 'none',
      folding: false,
      contextmenu: false,
      automaticLayout: true,
      overviewRulerLanes: 0,
      scrollbar: { alwaysConsumeMouseWheel: false },
      padding: { top: 8, bottom: 8 },
    });
    decorations = editor.createDecorationsCollection();
    const fit = () => {
      const h = Math.min(editor!.getContentHeight(), window.innerHeight * 0.62);
      host.style.height = `${h}px`;
    };
    editor.onDidContentSizeChange(fit);
    fit();
  });

  $effect(() => {
    if (!editor) return;
    if (editor.getValue() !== text) editor.setValue(text);
    editor.updateOptions({ lineNumbers: (n: number) => String(n + firstLine - 1) });
    decorations!.set(
      highlights.map((l) => ({
        range: new monaco.Range(l.start - firstLine + 1, 1, l.end - firstLine + 1, 1),
        options: { isWholeLine: true, className: `hl-${tone}` },
      })),
    );
    const first = highlights[0];
    if (first) editor.revealLineNearTop(first.start - firstLine + 1);
  });

  onDestroy(() => editor?.dispose());
</script>

<div class="pane" bind:this={host}></div>

<style>
  .pane { width: 100%; min-height: 48px; }
  :global(.hl-removed) { background: var(--diff-removed); }
  :global(.hl-added) { background: var(--diff-added); }
  :global(.hl-moved) { background: var(--diff-moved); }
</style>
