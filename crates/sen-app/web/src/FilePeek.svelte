<script lang="ts">
  import CodePane from './CodePane.svelte';
  import { file, type Rev } from './api';

  type Props = {
    /** A file of the newer version that this review does not change. */
    path: string;
    onback: () => void;
    /** Open it in the full file browser. */
    onbrowse: (rev: Rev, path: string) => void;
    ondefinition: (rev: Rev, path: string, line: number, name: string) => void;
  };
  let p: Props = $props();

  let text = $state<string | null | undefined>(undefined);
  $effect(() => {
    const path = p.path;
    text = undefined;
    file('head', path)
      .then((t) => {
        if (path === p.path) text = t;
      })
      .catch(() => {
        if (path === p.path) text = null;
      });
  });
</script>

<main class="peek">
  <div class="top">
    <div>
      <h2 class="code">{p.path}</h2>
      <p class="sub">Not changed in this review. Shown as of the newer version.</p>
    </div>
    <div class="actions">
      <button class="btn-link" onclick={() => p.onbrowse('head', p.path)}>Open in file browser</button>
      <button class="btn-action" onclick={p.onback}>Back to the change</button>
    </div>
  </div>
  <section class="pane">
    {#if text === undefined}
      <p class="sub">Loading…</p>
    {:else if text === null}
      <p class="sub">This file cannot be shown as text.</p>
    {:else}
      {#key p.path}
        <CodePane
          path={p.path}
          {text}
          firstLine={1}
          highlights={[]}
          tone="added"
          fill
          ondefinition={(line, name) => p.ondefinition('head', p.path, line, name)}
        />
      {/key}
    {/if}
  </section>
  <p class="keys">Esc or a change on the left: back to reading changes.</p>
</main>

<style>
  .peek { min-width: 0; }
  .top { display: flex; justify-content: space-between; align-items: flex-start; gap: 16px; margin-bottom: 14px; }
  h2 { font-size: 18px; margin: 0; overflow-wrap: anywhere; }
  .sub { color: var(--sub); margin: 4px 0 0; }
  .actions { display: flex; align-items: center; gap: 12px; flex: none; }
  .pane {
    height: calc(100vh - 260px); min-height: 240px; background: var(--paper); border-radius: 14px; overflow: hidden;
    padding: 8px 0;
  }
  .keys { color: var(--sub); font-size: 13px; margin-top: 10px; }
</style>
