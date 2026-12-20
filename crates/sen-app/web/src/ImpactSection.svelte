<script module lang="ts">
  // Once shown, callers stay shown for the rest of the run: the indexes are built by then.
  const shown = $state({ open: false });
</script>

<script lang="ts">
  import { impact, type Impact, type ItemRef, type Rev, type Use } from './api';
  import { HOW_WORD, fileName, lineRange } from './words';

  type Props = {
    /** The change's id. */
    id: string;
    onbrowse: (rev: Rev, path: string, line: number) => void;
  };
  let p: Props = $props();

  type State = { kind: 'loading' } | { kind: 'error'; text: string } | { kind: 'done'; available: boolean; impact: Impact | null };
  let state = $state<State>({ kind: 'loading' });

  $effect(() => {
    if (!shown.open) return;
    const id = p.id;
    state = { kind: 'loading' };
    impact(id)
      .then((r) => {
        if (id === p.id) state = { kind: 'done', ...r };
      })
      .catch((e) => {
        if (id === p.id) state = { kind: 'error', text: String(e) };
      });
  });

  const STATUS_WORD = { new: 'New', gone: 'No longer', kept: '' } as const;
  const who = (i: ItemRef | null, path: string) => (i ? (i.parent ? `${i.parent}::${i.name}` : i.name) : `${fileName(path)}, file level`);
  const at = (u: Use) =>
    `${fileName(u.path)} ${u.lines.length === 1 ? `line ${u.lines[0]}` : `lines ${u.lines.slice(0, 4).join(', ')}${u.lines.length > 4 ? ', …' : ''}`}`;
  const sure = $derived(state.kind === 'done' ? (state.impact?.users ?? []).filter((u) => u.how !== 'possibly') : []);
  const unsure = $derived(state.kind === 'done' ? (state.impact?.users ?? []).filter((u) => u.how === 'possibly') : []);
  const share = (c: { unresolved: number; calls: number }) => (c.calls ? Math.round((100 * c.unresolved) / c.calls) : 0);
</script>

<section class="impact">
  <h3>Who uses it</h3>
  {#if !shown.open}
    <p class="lead">
      <button class="btn-action" onclick={() => (shown.open = true)}>Show callers</button>
      <span class="sub">The first time, sen indexes both versions. That can take a moment on a large repository.</span>
    </p>
  {:else if state.kind === 'loading'}
    <p class="sub">Indexing both versions…</p>
  {:else if state.kind === 'error'}
    <p class="sub">Could not find callers: {state.text}</p>
  {:else if !state.available}
    <p class="sub">Callers need the sem backend, and a language it resolves calls in (Rust, Python, Go).</p>
  {:else if !state.impact}
    <p class="sub">This change is not inside an item sen can look up.</p>
  {:else}
    {@render body(state.impact)}
  {/if}
</section>

{#snippet row(u: Use)}
  <li>
    <span class={['status', u.status]}>{STATUS_WORD[u.status]}</span>
    <span class="who" title={u.item?.kind ?? ''}>{who(u.item, u.path)}</span>
    <span class="how">{HOW_WORD[u.how]}</span>
    <button class="btn-link inline" onclick={() => p.onbrowse(u.rev, u.path, u.lines[0])}>
      {at(u)}{u.rev === 'base' ? ', before' : ''}
    </button>
  </li>
{/snippet}

{#snippet body(i: Impact)}
  {#if sure.length}
    <ul>{#each sure as u}{@render row(u)}{/each}</ul>
  {:else}
    <p class="sub">No caller found {i.after ? 'in this version' : 'before'}.</p>
  {/if}
  {#if i.coverage && i.coverage.unresolved}
    <p class="sub caveat">
      {share(i.coverage)}% of the calls in this version ({i.coverage.unresolved} of {i.coverage.calls}) could not be resolved, so
      this list can miss callers.
    </p>
  {/if}
  {#if unsure.length}
    <h4>Same name, not resolved</h4>
    <p class="sub">These call something named {i.after?.name ?? i.before?.name}; sen could not tell what. Not checked.</p>
    <ul>{#each unsure as u}{@render row(u)}{/each}</ul>
  {/if}
  {#if i.reach && i.reach.count}
    <details>
      <summary>
        Reached from {i.reach.count}{i.reach.truncated ? '+' : ''} item{i.reach.count === 1 ? '' : 's'} within {i.reach.depth} calls
      </summary>
      <ul>
        {#each i.reach.items as [r, d]}
          <li>
            <span class="status">{d === 1 ? 'direct' : `${d} calls`}</span>
            <span class="who" title={r.kind}>{who(r, r.path)}</span>
            <button class="btn-link inline" onclick={() => p.onbrowse(i.after ? 'head' : 'base', r.path, r.start)}>
              {fileName(r.path)} {lineRange(r.start, r.end)}
            </button>
          </li>
        {/each}
      </ul>
    </details>
  {/if}
{/snippet}

<style>
  .impact { margin-top: 24px; max-width: 760px; }
  h3 { font-size: 16px; margin: 0 0 6px; }
  h4 { font-size: 14px; margin: 16px 0 2px; }
  .lead { display: flex; align-items: center; gap: 12px; margin: 0; }
  .sub { color: var(--sub); margin: 4px 0; }
  .caveat { font-size: 13px; }
  ul { list-style: none; padding: 0; margin: 4px 0; }
  li { display: grid; grid-template-columns: 84px minmax(0, 1fr) auto auto; gap: 12px; padding: 7px 0; border-top: 1px solid var(--hair); align-items: baseline; }
  .who { font-family: var(--font-code); font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .how { color: var(--sub); font-size: 13px; }
  .status { font-size: 12px; color: var(--sub); }
  .status.new { color: var(--action); font-weight: 600; }
  .status.gone { color: var(--sub); font-weight: 600; text-decoration: line-through; }
  details { margin-top: 12px; }
  summary { cursor: pointer; }
</style>
