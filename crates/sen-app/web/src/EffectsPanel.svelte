<script lang="ts">
  import type { Report } from './api';
  import { fx, start } from './effects.svelte';
  import { criticalChange, doesText, shortFn, shortType } from './words';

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
      {#if s.overview.changes.length}
        <h3>What changes do differently</h3>
        {#each s.overview.changes as c}
          <button class="item" onclick={() => index(c.change) >= 0 && p.onselect(index(c.change))}>
            <span class="code">{label(c.change)}</span>
            <small>
              {#each c.new as e}<span class="line"><b>now</b> {doesText(e)}</span>{/each}
              {#each c.gone as e}<span class="line"><b>no longer</b> {doesText(e)}</span>{/each}
              {#each c.critical as k}
                <span class="line">
                  <b>{k.status === 'new' ? 'new critical section' : k.status === 'gone' ? 'removed critical section' : 'critical section'}</b>
                  on {shortType(k.lock)}{criticalChange(k)}
                </span>
              {/each}
            </small>
          </button>
        {/each}
      {:else if !s.overview.conflicts.length}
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
  pre { white-space: pre-wrap; overflow-wrap: anywhere; font-size: 11px; max-height: 240px; overflow: auto; }
  /* The box is narrow: long button labels wrap instead of leaving it. */
  .fx :global(.btn-action) { white-space: normal; max-width: 100%; border-radius: 14px; text-align: center; }
  details { max-width: 100%; }
  .pair { font-size: 13px; margin: 4px 0; overflow-wrap: anywhere; }
  .item {
    display: block; width: 100%; text-align: left; background: transparent; border: 0; border-radius: 8px;
    padding: 5px 6px; color: var(--ink);
  }
  .item:hover { background: var(--hover); }
  .item .code { display: block; overflow-wrap: anywhere; }
  .item small { color: var(--sub); display: block; overflow-wrap: anywhere; }
  .item .line { display: block; margin-top: 2px; }
  .item b { color: var(--ink); font-weight: 600; }
  .fx { min-width: 0; overflow-wrap: anywhere; }
</style>
