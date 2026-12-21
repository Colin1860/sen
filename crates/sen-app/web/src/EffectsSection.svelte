<script lang="ts">
  import type { ChangeEffects, FxRow, Rev, Site } from './api';
  import { fx, start } from './effects.svelte';
  import { criticalChange, doesText, shortFn, shortType } from './words';

  type Props = {
    /** The change's effects, once both versions are built. */
    data: ChangeEffects | null;
    /** The change's file on each side, for links. */
    paths: [string | null, string | null];
    onbrowse: (rev: Rev, path: string, line: number) => void;
  };
  let p: Props = $props();

  const ORDER = { new: 0, gone: 1, kept: 2 } as const;
  const rows = $derived(p.data ? [...p.data.rows].sort((a, b) => ORDER[a.status] - ORDER[b.status]) : []);
  const changed = $derived(rows.filter((r) => r.status !== 'kept'));
  const kept = $derived(rows.filter((r) => r.status === 'kept'));
  const critical = $derived(
    p.data ? p.data.held.filter((h) => h.added.length || h.removed.length || h.status !== 'kept' || !(h.after ?? h.before)?.released) : [],
  );
  const notCompiled = $derived(p.data ? p.data.compiled.every((c) => c !== true) : false);

  const sites = (r: FxRow): [Rev, Site][] =>
    r.status === 'gone' ? r.before.map((s) => ['base', s]) : r.after.map((s) => ['head', s]);
  const path = (rev: Rev) => (rev === 'base' ? p.paths[0] : p.paths[1]);
  const WORD = { new: 'Now', gone: 'No longer', kept: '' } as const;
</script>

<section class="effects">
  <h3>What it does</h3>
  {#if !fx.status || fx.status.state === 'idle'}
    {#if fx.status?.state === 'idle' && fx.status.rust}
      <p class="lead">
        <button class="btn-action" onclick={() => start(false)}>Build and analyse</button>
        <span class="sub">Builds both versions once for this review, outside your checkout.</span>
      </p>
    {:else}
      <p class="sub">Effects are worked out for Rust only.</p>
    {/if}
  {:else if fx.status.state === 'running'}
    <p class="sub">{fx.status.steps.at(-1) ?? 'Starting'}…</p>
  {:else if fx.status.state !== 'done'}
    <p class="sub">See Effects at the top of the list on the left.</p>
  {:else if !p.data}
    <p class="sub">Not Rust code, or not part of a built library or binary.</p>
  {:else if notCompiled}
    <p class="sub">No compiled code for this item: a test, generic code nobody uses here, code behind a cfg, or not a function.</p>
  {:else}
    {#if p.data.compiled[0] === false || p.data.compiled[1] === false}
      <p class="sub caveat">Only {p.data.compiled[0] ? 'before' : 'after'} was compiled, so this cannot say what changed.</p>
    {/if}
    <p class="sub">Written on the code above, at the end of each line. A bar beside the line numbers marks a critical section.</p>
    {#if changed.length}
      <ul>
        {#each changed as r}{@render row(r)}{/each}
      </ul>
    {:else}
      <p>Does nothing new: same locks, waits, system calls, panics and allocations as before.</p>
    {/if}
    {#if critical.length}
      <h4>Changes to critical sections</h4>
      <ul>
        {#each critical as h}
          <li class="crit">
            <span class="what">
              {#if h.status === 'new'}New critical section on{:else if h.status === 'gone'}No longer a critical section on{:else}Holding{/if}
              <span class="code" title={h.lock}>{shortType(h.lock)}</span>{criticalChange(h)}
              {#if (h.after ?? h.before) && !(h.after ?? h.before)!.released}
                <span class="sub">(can still be held when the function returns)</span>
              {/if}
            </span>
          </li>
        {/each}
      </ul>
    {/if}
    {#if kept.length}
      <details>
        <summary>Unchanged: {kept.length} thing{kept.length === 1 ? '' : 's'} it did before too</summary>
        <ul>{#each kept as r}{@render row(r)}{/each}</ul>
      </details>
    {/if}
    <p class="sub caveat">
      For this machine's build, optimised. "Cannot tell" means a call sen could not follow (precompiled code, a function
      pointer, dyn); it is never counted as nothing.
    </p>
  {/if}
</section>

{#snippet row(r: FxRow)}
  <li>
    <span class="what">
      {#if r.status !== 'kept'}<span class={['status', r.status]}>{WORD[r.status]}</span>{/if}
      {doesText(r.effect)}
    </span>
    <span class="where">
      {#each sites(r).slice(0, 3) as [rev, s]}
        {#if path(rev)}
          <button
            class="btn-link inline"
            title={s.via.length ? `through ${s.via.map((v) => shortType(shortFn(v))).join(' → ')}` : 'right here'}
            onclick={() => p.onbrowse(rev, path(rev)!, s.line)}
          >
            line {s.line}{rev === 'base' ? ', before' : ''}
          </button>
        {/if}
      {/each}
    </span>
  </li>
{/snippet}

<style>
  .effects { margin-top: 24px; max-width: 760px; }
  h3 { font-size: 16px; margin: 0 0 6px; }
  h4 { font-size: 14px; margin: 16px 0 2px; }
  .lead { display: flex; align-items: center; gap: 12px; margin: 0; }
  .sub { color: var(--sub); margin: 4px 0; }
  .caveat { font-size: 13px; }
  ul { list-style: none; padding: 0; margin: 4px 0; }
  li { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 12px; padding: 7px 0; border-top: 1px solid var(--hair); align-items: baseline; }
  li.crit { grid-template-columns: minmax(0, 1fr); }
  .what { overflow-wrap: anywhere; }
  .where { display: flex; gap: 8px; font-size: 13px; }
  .status { font-size: 12px; font-weight: 600; margin-right: 6px; color: var(--action); }
  .status.gone { color: var(--sub); text-decoration: line-through; }
  details { margin-top: 12px; }
  summary { cursor: pointer; color: var(--sub); }
</style>
