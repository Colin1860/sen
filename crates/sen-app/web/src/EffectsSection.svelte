<script lang="ts">
  import { changeEffects, type ChangeEffects, type FxRow, type Rev, type Site } from './api';
  import { fx, start } from './effects.svelte';
  import { EFFECT_KIND, effectText, shortFn, shortType } from './words';

  type Props = {
    id: string;
    /** The change's file on each side, for links. */
    paths: [string | null, string | null];
    onbrowse: (rev: Rev, path: string, line: number) => void;
  };
  let p: Props = $props();

  let data = $state<ChangeEffects | null>(null);
  const done = $derived(fx.status?.state === 'done');

  $effect(() => {
    const id = p.id;
    if (!done) {
      data = null;
      return;
    }
    changeEffects(id)
      .then((d) => {
        if (id === p.id) data = d;
      })
      .catch(() => {
        if (id === p.id) data = null;
      });
  });

  const STATUS_WORD = { new: 'New', gone: 'No longer', kept: '' } as const;
  const ORDER = { new: 0, gone: 1, kept: 2 } as const;
  const rows = $derived(data ? [...data.rows].sort((a, b) => ORDER[a.status] - ORDER[b.status]) : []);
  const notCompiled = $derived(data ? data.compiled.every((c) => c !== true) : false);

  const sites = (r: FxRow): [Rev, Site][] =>
    r.status === 'gone' ? r.before.map((s) => ['base', s]) : r.after.map((s) => ['head', s]);
  const path = (rev: Rev) => (rev === 'base' ? p.paths[0] : p.paths[1]);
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
  {:else if !data}
    <p class="sub">Not Rust code, or not part of a built library or binary.</p>
  {:else if notCompiled}
    <p class="sub">
      No compiled code for this item: a test, generic code nobody uses here, code behind a cfg, or not a function.
    </p>
  {:else}
    {#if data.compiled[0] === false || data.compiled[1] === false}
      <p class="sub caveat">
        Only {data.compiled[0] ? 'before' : 'after'} was compiled, so this cannot say what changed.
      </p>
    {/if}
    {#if !rows.length}
      <p class="sub">No locks, waits, system calls, panics or allocations found, and no call sen could not follow.</p>
    {:else}
      <ul>
        {#each rows as r}
          <li>
            <span class={['status', r.status]}>{STATUS_WORD[r.status]}</span>
            <span class="fx-tag {r.effect.kind}">{EFFECT_KIND[r.effect.kind]}</span>
            <span class="what">{effectText(r.effect)}</span>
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
        {/each}
      </ul>
    {/if}
    {#each data.held.filter((h) => h.added.length || h.removed.length || h.status !== 'kept' || !(h.after ?? h.before)?.released) as h}
      <div class="held">
        <h4>
          {#if h.status !== 'kept'}<span class={['status', h.status]}>{STATUS_WORD[h.status]}</span>{/if}
          While holding <span class="code" title={h.lock}>{shortType(h.lock)}</span>
        </h4>
        {#if (h.after ?? h.before) && !(h.after ?? h.before)!.released}
          <p class="sub caveat">The guard can leave the function still held: the lock stays taken after it returns.</p>
        {/if}
        {#each h.added as e}
          <p class="under"><span class="status new">New</span> <span class="fx-tag {e.kind}">{EFFECT_KIND[e.kind]}</span> {effectText(e)}</p>
        {/each}
        {#each h.removed as e}
          <p class="under"><span class="status gone">No longer</span> <span class="fx-tag {e.kind}">{EFFECT_KIND[e.kind]}</span> {effectText(e)}</p>
        {/each}
      </div>
    {/each}
    <p class="sub caveat">
      For this machine's build, optimised. "Cannot tell" means a call sen could not follow (precompiled code, a function
      pointer, dyn); it is never counted as nothing.
    </p>
  {/if}
</section>

<style>
  .effects { margin-top: 24px; max-width: 760px; }
  h3 { font-size: 16px; margin: 0 0 6px; }
  h4 { font-size: 14px; margin: 14px 0 2px; font-weight: 600; }
  .lead { display: flex; align-items: center; gap: 12px; margin: 0; }
  .sub { color: var(--sub); margin: 4px 0; }
  .caveat { font-size: 13px; }
  ul { list-style: none; padding: 0; margin: 4px 0; }
  li { display: grid; grid-template-columns: 76px 96px minmax(0, 1fr) auto; gap: 10px; padding: 7px 0; border-top: 1px solid var(--hair); align-items: baseline; }
  .what { font-family: var(--font-code); font-size: 13px; overflow-wrap: anywhere; }
  .where { display: flex; gap: 8px; font-size: 13px; }
  li :global(.fx-tag) { justify-self: start; }
  .status { font-size: 12px; color: var(--sub); }
  .status.new { color: var(--action); font-weight: 600; }
  .status.gone { color: var(--sub); font-weight: 600; text-decoration: line-through; }
  .under { margin: 3px 0; font-size: 13px; }
  .under :global(.fx-tag) { margin-right: 4px; }
</style>
