<script lang="ts">
  import type { Change, Report } from './api';
  import EffectsPanel from './EffectsPanel.svelte';
  import FileTreeBox from './FileTreeBox.svelte';
  import { follow } from './effects.svelte';
  import { GROUPS } from './review';
  import { fileName, groupOf, groupTitles, lifecycle, name, tagOf, subtitle, testWhy, type Group } from './words';

  type Props = {
    report: Report;
    ordered: (readonly [Change, number])[];
    /** The change on screen, if any. */
    selected: number | null;
    read: Set<number>;
    onselect: (i: number) => void;
    /** Show a file this review does not change, in place of the change. */
    onpeek: (path: string) => void;
    /** The file shown that way, if any. */
    peek: string | null;
  };
  let { report, ordered, selected, read, onselect, onpeek, peek }: Props = $props();

  const inGroup = (g: Group) => ordered.filter(([c]) => groupOf(c) === g);
  /** Items the change takes away or adds, counted. */
  const removed = $derived(report.changes.filter((c) => lifecycle(c) === 'removed').length);
  const added = $derived(report.changes.filter((c) => lifecycle(c) === 'new').length);

  // Keep the selected change in sight when it changes from elsewhere (j / k, marking as
  // read). Not after a click in here: the list must not jump under the pointer.
  let aside: HTMLElement;
  let clicked: number | null = null;
  let last: number | null | undefined;
  function choose(i: number) {
    clicked = i;
    onselect(i);
  }
  $effect(() => {
    const now = selected;
    if (last !== undefined && now !== last && now !== clicked) {
      aside.querySelector('.item.on')?.scrollIntoView({ block: 'nearest' });
    }
    last = now;
    clicked = null;
  });
  $effect(() => follow(`${report.base}..${report.head}`));
</script>

<aside bind:this={aside}>
  <FileTreeBox {report} {ordered} {selected} onselect={choose} {onpeek} {peek} />
  <EffectsPanel {report} onselect={choose} />
  {#if removed || added}
    <p class="tally">
      {#if removed}<span class="tag removed">{removed} removed</span>{/if}
      {#if added}<span class="tag new">{added} new</span>{/if}
    </p>
  {/if}
  {#each GROUPS as g}
    {#if inGroup(g).length}
      <section>
      <h2 class={{ first: g === 'reading' }}>
        {groupTitles[g]}
        <span class="count" title="Read, of all in this section">{inGroup(g).filter(([, i]) => read.has(i)).length} of {inGroup(g).length}</span>
      </h2>
      {#each inGroup(g) as [c, i] (i)}
        <button class={['item', { on: i === selected }]} onclick={() => choose(i)}>
          <span class={['code', { gone: lifecycle(c) === 'removed' }]}>{name(c)}</span>
          <small>
            {#if lifecycle(c)}<span class={['tag', tagOf(c)?.cls]}>{tagOf(c)?.word}</span>{/if}
            {#if testWhy(c)}<span class="tag test" title={`Test code: ${testWhy(c)}`}>Test</span>{/if}
            {subtitle(c)}
          </small>
          {#if read.has(i)}<span class="tick" aria-label="read">✓</span>{/if}
        </button>
      {/each}
      </section>
    {/if}
  {/each}
  {#if report.skipped.length}
    <section>
    <h2>Not shown <span class="count">{report.skipped.length}</span></h2>
    {#each report.skipped as s}
      <p class="skipped"><span class="code">{fileName(s.path)}</span> <small>{s.reason}</small></p>
    {/each}
    </section>
  {/if}
</aside>

<style>
  aside { min-height: 0; overflow-y: auto; padding: 0 0 40px 12px; }
  /* Not padding: pinned headings would stop below it. */
  aside::before { content: ''; display: block; height: 20px; }
  /* A section's heading stays pinned while its changes scroll by. */
  section { margin-bottom: 22px; }
  h2 {
    position: sticky; top: 0; z-index: 1; display: flex; align-items: baseline; justify-content: space-between; gap: 8px;
    margin: 0 0 6px; padding: 10px 12px 8px; background: var(--ground);
    border-top: 2px solid var(--hair); font-size: 18px; line-height: 1.25;
  }
  h2.first { border-top-color: var(--action); color: var(--action); }
  .count { font-size: 12px; font-weight: 400; color: var(--sub); white-space: nowrap; }
  .tally { margin: 0 0 12px 12px; }
  .item {
    display: grid; grid-template-columns: minmax(0, 1fr) auto; width: 100%; min-height: 48px; text-align: left;
    background: transparent; border: 0; border-radius: 10px; padding: 6px 12px; color: var(--ink);
  }
  .item { scroll-margin: 52px 0 12px; }
  .item:hover { background: var(--hover); }
  .item.on { background: var(--paper); }
  .item small { grid-column: 1; color: var(--sub); font-size: 13px; }
  .item .tick { grid-row: 1 / 3; grid-column: 2; align-self: center; color: var(--tick); font-weight: 700; }
  /* Long names break inside the column instead of running into the code. */
  .item .code, .item small { overflow-wrap: anywhere; min-width: 0; }
  .gone { text-decoration: line-through; text-decoration-thickness: 1.5px; }
  .skipped { margin: 4px 12px; }
  .skipped small { color: var(--sub); }
</style>
