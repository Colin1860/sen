<script lang="ts">
  import type { NewIn, Report } from './api';
  import { fx, start } from './effects.svelte';
  import { EFFECT_KIND, effectText, shortFn, shortType } from './words';

  type Props = {
    report: Report;
    onselect: (i: number) => void;
  };
  let p: Props = $props();

  const s = $derived(fx.status);
  const index = (id: string) => p.report.change_ids.indexOf(id);
  const label = (id: string) => {
    const c = p.report.changes[index(id)];
    return c?.label ?? c?.after[0]?.path ?? c?.before[0]?.path ?? id;
  };
  const sections = $derived(
    s?.state === 'done'
      ? ([
          ['Does something new', s.overview.new],
          ['More happens under a lock', s.overview.under_locks],
          ['No longer does', s.overview.gone],
        ] as [string, NewIn[]][])
      : [],
  );
</script>

{#if s && !(s.state === 'idle' && !s.rust)}
  <section class="fx">
    <h2>Effects</h2>
    {#if s.state === 'idle'}
      <p class="sub">
        Locks, waits, system calls, panics and allocations of each changed function, before and after. sen builds both
        versions optimised, for this machine, in a copy outside your checkout. Building runs the MR's build scripts and
        macros.
      </p>
      <button class="btn-action small" onclick={() => start(false)}>Build and analyse</button>
    {:else if s.state === 'running'}
      <p class="sub busy">{s.steps.at(-1) ?? 'Starting'}…</p>
    {:else if s.state === 'needs_network'}
      <p class="sub">Some dependencies are not on this machine yet. sen builds offline unless you allow this once.</p>
      <details><summary>What cargo said</summary><pre>{s.message}</pre></details>
      <button class="btn-action small" onclick={() => start(true)}>Fetch dependencies online, this once</button>
    {:else if s.state === 'failed'}
      <p class="sub">The build failed.</p>
      <details><summary>What went wrong</summary><pre>{s.message}</pre></details>
      <button class="btn-action small" onclick={() => start(false)}>Try again</button>
    {:else}
      {#if s.overview.conflicts.length}
        <h3 class="warn">Possible deadlock</h3>
        {#each s.overview.conflicts as [a, b]}
          <p class="pair">
            <span class="code" title={a.first}>{shortType(a.first)}</span> then
            <span class="code" title={a.second}>{shortType(a.second)}</span> in
            <span class="code" title={a.function}>{shortType(shortFn(a.function))}</span>, the other way round in
            <span class="code" title={b.function}>{shortType(shortFn(b.function))}</span>
          </p>
        {/each}
      {/if}
      {#each sections as [title, list]}
        {#if list.length}
          <h3>{title}</h3>
          {#each list as n}
            <button class="item" onclick={() => index(n.change) >= 0 && p.onselect(index(n.change))}>
              <span class="code">{label(n.change)}</span>
              <small>
                {#each n.effects.slice(0, 4) as e}
                  <span class="fx-tag {e.kind}">{EFFECT_KIND[e.kind]}</span> {effectText(e)}<br />
                {/each}
                {#if n.effects.length > 4}and {n.effects.length - 4} more{/if}
              </small>
            </button>
          {/each}
        {/if}
      {/each}
      {#if !sections.some(([, l]) => l.length) && !s.overview.conflicts.length}
        <p class="sub">Nothing new in {s.overview.compared} compiled change{s.overview.compared === 1 ? '' : 's'}.</p>
      {/if}
      {#if s.overview.not_compiled}
        <p class="sub small">
          {s.overview.not_compiled} Rust change{s.overview.not_compiled === 1 ? ' has' : 's have'} no compiled code: tests,
          generic code nobody uses here, or not functions.
        </p>
      {/if}
      <button class="btn-link inline small" onclick={() => start(false)}>Build again</button>
    {/if}
  </section>
{/if}

<style>
  .fx { margin: 0 12px 16px; padding: 10px 12px; border: 1px solid var(--hair); border-radius: 12px; }
  h2 { font-size: 15px; margin: 0 0 6px; }
  h3 { font-size: 13px; margin: 12px 0 4px; }
  h3.warn { color: var(--action); }
  .sub { color: var(--sub); font-size: 13px; margin: 4px 0 8px; }
  .small { font-size: 12px; }
  .busy { font-style: italic; }
  pre { white-space: pre-wrap; font-size: 11px; max-height: 240px; overflow: auto; }
  .pair { font-size: 13px; margin: 4px 0; overflow-wrap: anywhere; }
  .item {
    display: block; width: 100%; text-align: left; background: transparent; border: 0; border-radius: 8px;
    padding: 5px 6px; color: var(--ink);
  }
  .item:hover { background: var(--hover); }
  .item .code { display: block; overflow-wrap: anywhere; }
  .item small { color: var(--sub); display: block; overflow-wrap: anywhere; }
  .fx { min-width: 0; overflow-wrap: anywhere; }
</style>
