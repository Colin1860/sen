<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import type { ScrollPair } from './scrollSync.svelte';
  import { languageOf, monaco } from './monaco';
  import type { Lines } from './api';
  import type { LineNote, Section } from './effectNotes';

  type Props = {
    path: string;
    text: string;
    /** File line number of the first line of `text`. */
    firstLine: number;
    /** File line numbers to highlight. */
    highlights: Lines[];
    tone: 'removed' | 'added' | 'moved';
    /** Fill the space given by the parent instead of growing with the text. */
    fill?: boolean;
    /** Scroll together with the panes of this pair. */
    pair?: ScrollPair;
    /** A file line to scroll to and mark, as when following a search hit. */
    target?: number;
    /** File lines edited inside moved code: drawn over the highlight as removed or added. */
    edits?: Lines[];
    editTone?: 'removed' | 'added';
    /** File lines that carry a note. */
    noted?: Lines[];
    /** The selected file lines, or null when nothing is selected. */
    onselect?: (lines: Lines | null) => void;
    /** `n` pressed in the code: write a note on the selection. */
    onnote?: () => void;
    /** Go to the definition of the name at this file line (F12, or Cmd/Ctrl-click). */
    ondefinition?: (line: number, name: string) => void;
    /** What lines do (effects), written at their end. */
    effectNotes?: LineNote[];
    /** Critical sections, drawn as a bar beside the lines. */
    sections?: Section[];
  };
  let { path, text, firstLine, highlights, tone, fill = false, pair, target, edits = [], editTone = 'added', noted = [], onselect, onnote, ondefinition, effectNotes = [], sections = [] }: Props = $props();

  let host: HTMLDivElement;
  let editor: monaco.editor.IStandaloneCodeEditor | undefined;
  let decorations: monaco.editor.IEditorDecorationsCollection | undefined;

  onMount(() => {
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
      // Rounded corners are filled with the paper colour, which shows on changed lines.
      roundedSelection: false,
      folding: false,
      contextmenu: false,
      automaticLayout: true,
      overviewRulerLanes: 0,
      scrollbar: { alwaysConsumeMouseWheel: false },
      padding: { top: 8, bottom: 8 },
      glyphMargin: noted.length > 0 || !!onnote,
    });
    editor.onDidChangeCursorSelection((e) => {
      const s = e.selection;
      if (s.isEmpty()) return onselect?.(null);
      // A selection ending at column 1 of a line does not take that line.
      const endLine = s.endColumn === 1 && s.endLineNumber > s.startLineNumber ? s.endLineNumber - 1 : s.endLineNumber;
      onselect?.({ start: s.startLineNumber + firstLine - 1, end: endLine + firstLine - 1 });
    });
    if (onnote) editor.addCommand(monaco.KeyCode.KeyN, () => onnote!());
    if (ondefinition) {
      const goTo = (pos: monaco.IPosition | null) => {
        const word = pos && editor!.getModel()?.getWordAtPosition(pos);
        if (word) ondefinition(pos.lineNumber + firstLine - 1, word.word);
      };
      editor.addCommand(monaco.KeyCode.F12, () => goTo(editor!.getPosition()));
      editor.onMouseDown((e) => {
        if ((e.event.metaKey || e.event.ctrlKey) && e.target.position) goTo(e.target.position);
      });
    }
    decorations = editor.createDecorationsCollection();
    const fit = () => {
      if (fill) return;
      const h = Math.min(editor!.getContentHeight(), window.innerHeight * 0.62);
      host.style.height = `${h}px`;
    };
    editor.onDidContentSizeChange(fit);
    fit();
    // The first changed line lines up with the other side's.
    if (pair) leave = pair.join(editor, () => Math.max(1, (highlights[0]?.start ?? firstLine) - firstLine + 1));
  });
  let leave: (() => void) | undefined;

  $effect(() => {
    if (!editor) return;
    if (editor.getValue() !== text) editor.setValue(text);
    editor.updateOptions({ lineNumbers: (n: number) => String(n + firstLine - 1) });
    // Edited lines get their own colour, so the highlight leaves them out.
    const edited = new Set(edits.flatMap((l) => Array.from({ length: l.end - l.start + 1 }, (_, k) => l.start + k)));
    const plain = highlights.flatMap((l) => {
      const out: Lines[] = [];
      for (let n = l.start; n <= l.end; n++) {
        if (edited.has(n)) continue;
        const last = out[out.length - 1];
        if (last && last.end === n - 1) last.end = n;
        else out.push({ start: n, end: n });
      }
      return out;
    });
    const marks: monaco.editor.IModelDeltaDecoration[] = plain.map((l) => ({
      range: new monaco.Range(l.start - firstLine + 1, 1, l.end - firstLine + 1, 1),
      options: { isWholeLine: true, className: `hl-${tone}` },
    }));
    for (const l of edits) {
      marks.push({
        range: new monaco.Range(l.start - firstLine + 1, 1, l.end - firstLine + 1, 1),
        options: { isWholeLine: true, className: `hl-edit-${editTone}` },
      });
    }
    if (target) {
      marks.push({
        range: new monaco.Range(target - firstLine + 1, 1, target - firstLine + 1, 1),
        options: { isWholeLine: true, className: 'hl-target' },
      });
      editor.revealLineInCenter(target - firstLine + 1);
    } else {
      const first = highlights[0];
      if (first) editor.revealLineNearTop(first.start - firstLine + 1);
    }
    for (const l of noted) {
      if (l.end < firstLine) continue;
      marks.push({
        range: new monaco.Range(Math.max(1, l.start - firstLine + 1), 1, l.end - firstLine + 1, 1),
        options: { isWholeLine: true, glyphMarginClassName: 'note-glyph', glyphMarginHoverMessage: { value: 'Your note' } },
      });
    }
    const shown = (line: number) => line >= firstLine && line - firstLine + 1 <= editor!.getModel()!.getLineCount();
    for (const c of sections) {
      const start = Math.max(c.start, firstLine);
      if (!shown(start)) continue;
      const end = Math.min(c.end, firstLine + editor.getModel()!.getLineCount() - 1);
      marks.push({
        range: new monaco.Range(start - firstLine + 1, 1, end - firstLine + 1, 1),
        options: { isWholeLine: true, linesDecorationsClassName: c.changed ? 'fx-critical changed' : 'fx-critical' },
      });
      marks.push({
        range: new monaco.Range(start - firstLine + 1, 1, start - firstLine + 1, 1),
        options: { isWholeLine: true, hoverMessage: { value: c.hover } },
      });
    }
    const byLine = new Map<number, LineNote[]>();
    for (const n of effectNotes) if (shown(n.line)) byLine.set(n.line, [...(byLine.get(n.line) ?? []), n]);
    for (const [line, ns] of byLine) {
      const l = line - firstLine + 1;
      const col = editor.getModel()!.getLineMaxColumn(l);
      const status = ns.some((n) => n.status === 'new') ? 'new' : ns.some((n) => n.status === 'gone') ? 'gone' : 'kept';
      marks.push({
        // Injected text needs a range with content: Monaco drops it on an empty one here.
        range: new monaco.Range(l, 1, l, col),
        options: {
          after: { content: `   ${ns.map((n) => n.text).join(' · ')}`, inlineClassName: `fx-note ${status}` },
          hoverMessage: ns.map((n) => ({ value: `${n.text}. ${n.hover}` })),
        },
      });
    }
    decorations!.set(marks);
  });

  onDestroy(() => {
    leave?.();
    editor?.dispose();
  });
</script>

<div class={['pane', { fill }]} bind:this={host}></div>

<style>
  .pane { width: 100%; min-height: 48px; }
  .pane.fill { height: 100%; }
  /* Monaco paints line highlights over the selection; ours are opaque and would hide it. */
  .pane :global(.view-overlays) { isolation: isolate; }
  .pane :global(.view-overlays .cslr) { z-index: 1; }
  :global(.hl-target) { background: var(--hover); box-shadow: inset 3px 0 0 var(--action); }
  :global(.hl-removed) { background: var(--del); }
  :global(.hl-added) { background: var(--add); }
  :global(.hl-moved) { background: var(--same); }
  :global(.hl-edit-removed) { background: var(--del); box-shadow: inset 3px 0 0 color-mix(in srgb, var(--ink) 45%, transparent); }
  :global(.hl-edit-added) { background: var(--add); box-shadow: inset 3px 0 0 color-mix(in srgb, var(--ink) 45%, transparent); }
  :global(.fx-note) { color: var(--sub); font-style: italic; font-size: 12px; }
  :global(.fx-note.new) { color: var(--action); font-weight: 600; }
  :global(.fx-note.gone) { color: var(--sub); text-decoration: line-through; }
  :global(.fx-critical) { border-left: 3px solid color-mix(in srgb, var(--sub) 55%, transparent); margin-left: 4px; }
  :global(.fx-critical.changed) { border-left-color: var(--action); }
  :global(.note-glyph) { background: var(--action); width: 4px !important; margin-left: 6px; border-radius: 2px; }
</style>
