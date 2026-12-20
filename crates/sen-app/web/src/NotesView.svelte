<script lang="ts">
  import type { Note, Report } from './api';
  import NoteCard from './NoteCard.svelte';
  import NoteComposer from './NoteComposer.svelte';
  import { toMarkdown } from './notes';
  import { notes } from './notes.svelte';
  import { showNotice } from './notice.svelte';

  type Props = {
    report: Report;
    /** Show a note's code. */
    onshow: (n: Note) => void;
  };
  let { report, onshow }: Props = $props();

  async function copy() {
    try {
      await navigator.clipboard.writeText(toMarkdown(report, notes.list));
      showNotice(`Copied ${notes.list.length} ${notes.list.length === 1 ? 'note' : 'notes'} as markdown.`);
    } catch (e) {
      showNotice(`Could not copy: ${e}`);
    }
  }
</script>

<main>
  <div class="top">
    <div>
      <h2>Your notes</h2>
      <p class="sub">Private to you, kept on this computer. {notes.open} open, {notes.list.length - notes.open} done.</p>
    </div>
    <div class="row">
      <button class="btn-ink" disabled={!notes.list.length} onclick={copy}>Copy all as markdown</button>
      <button class="btn-action" onclick={() => notes.start(null)}>Note on the whole review</button>
    </div>
  </div>
  {#if !notes.saved}
    <p>Notes cannot be kept: this review is not in sen’s store.</p>
  {/if}
  {#if notes.draft && !notes.draft.at}
    <NoteComposer where="On the whole review" onsave={(t) => notes.save(t)} oncancel={() => (notes.draft = null)} />
  {/if}
  <div class="list">
    {#each notes.list as n (n.id)}
      <NoteCard note={n} showWhere onchanged={notes.changed} onjump={n.anchor ? () => onshow(n) : undefined} />
    {:else}
      {#if notes.saved}<p class="sub">No notes yet. Select lines in a change and press n, or use the Note button above the code.</p>{/if}
    {/each}
  </div>
</main>

<style>
  main { padding: 20px 28px 40px; max-width: 880px; }
  .top { display: flex; justify-content: space-between; align-items: flex-start; gap: 16px; }
  h2 { font-size: 22px; margin: 0; }
  .sub { margin: 2px 0 16px; }
  .row { display: flex; gap: 10px; align-items: center; flex-wrap: wrap; }
  .list { display: flex; flex-direction: column; gap: 10px; margin-top: 12px; }
</style>
