<script lang="ts">
  import CodePane from './CodePane.svelte';
  import { file, type Lines, type Region, type Rev } from './api';
  import type { Placed } from './effectNotes';
  import type { ScrollPair } from './scrollSync.svelte';

  type Props = {
    region: Region;
    rev: Rev;
    caption: string;
    tone: 'removed' | 'added' | 'moved';
    wholeFile: boolean;
    /** Open this file in the browser. */
    onopen?: () => void;
    /** Open this place in VS Code, on the user's checkout. */
    onedit?: () => void;
    /** File lines edited inside moved code. */
    edits?: Lines[];
    /** File lines with a note. */
    noted?: Lines[];
    /** Write a note on these file lines. */
    onnote?: (lines: Lines) => void;
    ondefinition?: (line: number, name: string) => void;
    /** Effects placed on this side's lines. */
    placed?: Placed;
    /** Scrolls together with the other side's pane. */
    pair?: ScrollPair;
  };
  let { region, rev, caption, tone, wholeFile, onopen, onedit, edits = [], noted = [], onnote, ondefinition, placed, pair }: Props = $props();

  // The lines selected in the code; without a selection a note goes on the first changed
  // lines, or else the whole item.
  let selection = $state<Lines | null>(null);
  const note = () => onnote?.(selection ?? region.changed[0] ?? region.item);

  let text = $state<string | null | undefined>(undefined);
  $effect(() => {
    text = undefined;
    file(rev, region.path).then((t) => (text = t));
  });

  const view = $derived.by(() => {
    if (text == null) return null;
    const lines = text.split(/(?<=\n)/);
    const [start, end] = wholeFile ? [1, lines.length] : [region.item.start, region.item.end];
    return { text: lines.slice(start - 1, end).join('').replace(/\n$/, ''), firstLine: start };
  });
</script>

<section class="region">
  <header>
    <span>{caption}</span>
    <span class="actions">
      {#if onnote}<button class="btn-link" onclick={note} title="Select lines first, or press n in the code">{selection ? 'Note on selection' : 'Note'}</button>{/if}
      {#if onopen}<button class="btn-link" onclick={onopen}>Open file</button>{/if}
      {#if onedit}<button class="btn-link" onclick={onedit}>VS Code</button>{/if}
    </span>
  </header>
  {#if text === undefined}
    <p class="note">Loading…</p>
  {:else if view === null}
    <p class="note">This file does not exist at {rev}.</p>
  {:else}
    {#key `${region.path}:${view.firstLine}:${wholeFile}`}
      <CodePane path={region.path} text={view.text} firstLine={view.firstLine} highlights={region.changed} {tone} {edits} editTone={rev === 'base' ? 'removed' : 'added'} {noted} effectNotes={placed?.notes} sections={placed?.sections} {pair} onselect={(l) => (selection = l)} onnote={onnote ? note : undefined} {ondefinition} />
    {/key}
  {/if}
</section>

<style>
  .region { background: var(--paper); border-radius: 14px; overflow: hidden; min-width: 0; }
  header {
    display: flex; justify-content: space-between; align-items: center; gap: 8px;
    padding: 8px 12px 8px 16px; border-bottom: 1px solid var(--hair2); font-size: 14px; min-height: 45px;
  }
  .note { padding: 16px; margin: 0; color: var(--sub); }
</style>
