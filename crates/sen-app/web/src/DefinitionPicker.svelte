<script lang="ts">
  // Several possible definitions, or only matches by name: listed, never jumped to.
  import type { Definition, ItemRef } from './api';
  import { fileName, lineRange } from './words';

  type Props = {
    name: string;
    def: Definition;
    onpick: (t: ItemRef) => void;
    onclose: () => void;
  };
  let p: Props = $props();

  const lead = $derived(
    p.def.found === 'one_of'
      ? `${p.name} is one of these, depending on the build:`
      : `sen could not resolve ${p.name}${p.def.why ? ` (${p.def.why})` : ''}. Items with that name, not checked:`,
  );
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && p.onclose()} />

<div class="def-picker" role="dialog" aria-label="Definitions of {p.name}">
  <header>
    <b>{p.name}</b>
    <button class="btn-link" onclick={p.onclose}>Close</button>
  </header>
  <p>{lead}</p>
  <ul>
    {#each p.def.targets as t}
      <li>
        <button class="btn-link inline" onclick={() => p.onpick(t)}>
          {t.parent ? `${t.parent}::` : ''}{t.name}
        </button>
        <span>{t.kind}, {fileName(t.path)} {lineRange(t.start, t.end)}</span>
      </li>
    {/each}
  </ul>
  {#if p.def.truncated}<p>More items have this name; only the first {p.def.targets.length} are listed.</p>{/if}
</div>

<style>
  .def-picker {
    position: fixed; right: 24px; bottom: 24px; z-index: 20; width: min(520px, calc(100vw - 48px));
    max-height: 60vh; overflow: auto; background: var(--paper); border-radius: 14px; padding: 12px 16px;
    box-shadow: 0 8px 30px rgb(0 0 0 / 0.18);
  }
  header { display: flex; justify-content: space-between; align-items: center; font-family: var(--font-code); }
  p { color: var(--sub); margin: 6px 0; font-size: 14px; }
  ul { list-style: none; padding: 0; margin: 0; }
  li { display: flex; justify-content: space-between; gap: 12px; padding: 6px 0; border-top: 1px solid var(--hair); }
  li button { font-family: var(--font-code); font-size: 13px; text-align: left; }
  li span { color: var(--sub); font-size: 13px; white-space: nowrap; }
</style>
