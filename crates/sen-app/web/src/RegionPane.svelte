<script lang="ts">
  import CodePane from './CodePane.svelte';
  import { file, type Region, type Rev } from './api';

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
  };
  let { region, rev, caption, tone, wholeFile, onopen, onedit }: Props = $props();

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
      {#if onopen}<button class="open" onclick={onopen}>Open file</button>{/if}
      {#if onedit}<button class="open" onclick={onedit}>VS Code</button>{/if}
    </span>
  </header>
  {#if text === undefined}
    <p class="note">Loading…</p>
  {:else if view === null}
    <p class="note">This file does not exist at {rev}.</p>
  {:else}
    {#key `${region.path}:${view.firstLine}:${wholeFile}`}
      <CodePane path={region.path} text={view.text} firstLine={view.firstLine} highlights={region.changed} {tone} />
    {/key}
  {/if}
</section>

<style>
  .region { background: var(--paper); border-radius: 14px; overflow: hidden; min-width: 0; }
  header {
    display: flex; justify-content: space-between; align-items: center; gap: 8px;
    padding: 8px 12px 8px 16px; border-bottom: 1px solid var(--hair2); font-size: 14px; min-height: 45px;
  }
  .open {
    border: 0; background: none; color: var(--action); font-size: 13px; text-decoration: underline;
    padding: 4px 6px; border-radius: 6px;
  }
  .note { padding: 16px; margin: 0; color: var(--sub); }
</style>
