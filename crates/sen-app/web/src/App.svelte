<script lang="ts">
  import { report as loadReport, type Change, type Report } from './api';
  import { facts, fileName, groupOf, groupTitles, headline, name, subtitle, type Group } from './words';
  import RegionPane from './RegionPane.svelte';

  let report = $state<Report | null>(null);
  let error = $state<string | null>(null);
  // The selected change lives in the URL fragment next to the token: `#t=…&c=3`.
  const params = () => new URLSearchParams(location.hash.slice(1));
  let selected = $state(Number(params().get('c') ?? 0) || 0);
  let wholeFile = $state(false);
  // Read marks live in memory for now; they are stored with milestone 4.
  let read = $state<Set<number>>(new Set());

  loadReport().then((r) => (report = r)).catch((e) => (error = String(e)));

  const groups: Group[] = ['reading', 'moved', 'looks'];
  const ordered = $derived(
    report ? groups.flatMap((g) => report!.changes.map((c, i) => [c, i] as const).filter(([c]) => groupOf(c) === g)) : [],
  );
  const change = $derived(report?.changes[selected]);

  function select(i: number) {
    selected = i;
    wholeFile = false;
    const p = params();
    p.set('c', String(i));
    history.replaceState(null, '', `#${p}`);
  }

  function step(d: number) {
    const pos = ordered.findIndex(([, i]) => i === selected);
    const next = ordered[pos + d];
    if (next) select(next[1]);
  }

  function toggleRead(i: number) {
    const s = new Set(read);
    s.has(i) ? s.delete(i) : s.add(i);
    read = s;
  }

  function onKey(e: KeyboardEvent) {
    if (e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement) return;
    if (e.key === 'j') step(1);
    else if (e.key === 'k') step(-1);
    else if (e.key === 'f') wholeFile = !wholeFile;
    else if (e.key === 'm') toggleRead(selected);
  }

  const moving = (c: Change) => ['Moved', 'MovedEdited', 'Reordered', 'Renamed', 'Cosmetic'].includes(c.verdict.kind);
  const inGroup = (g: Group) => ordered.filter(([c]) => groupOf(c) === g);
  const heading = $derived(change ? headline(change) : ['', '']);
  const tone = $derived(change ? moving(change) : false);
</script>

<svelte:window onkeydown={onKey} />

<header class="sky">
  <div class="title">
    <h1>{report?.title ?? 'Chihiro'}</h1>
    {#if report}<p>{report.base.slice(0, 10)} to {report.head.slice(0, 10)}</p>{/if}
  </div>
  {#if report}
    <nav class="lanterns" aria-label="Changes">
      {#each ordered as [c, i] (i)}
        <button
          class={['lantern', { lit: read.has(i), current: i === selected }]}
          title={name(c)}
          aria-label={`${name(c)}${read.has(i) ? ', read' : ''}`}
          onclick={() => select(i)}
        ></button>
      {/each}
    </nav>
    <p class="progress">{read.size} of {report.changes.length} read</p>
  {/if}
</header>

{#if error}
  <p class="error">Could not load the review: {error}</p>
{:else if !report}
  <p class="loading">Loading…</p>
{:else if report.changes.length === 0}
  <p class="loading">Nothing changed between these commits.</p>
{:else}
  <div class="layout">
    <aside>
      {#each groups as g}
        {#if inGroup(g).length}
          <h2>{groupTitles[g]}</h2>
          {#each inGroup(g) as [c, i] (i)}
            <button class={['item', { active: i === selected }]} onclick={() => select(i)}>
              <span class="code">{name(c)}</span>
              <small>{subtitle(c)}</small>
              {#if read.has(i)}<span class="tick" aria-label="read">✓</span>{/if}
            </button>
          {/each}
        {/if}
      {/each}
      {#if report.skipped.length}
        <h2>Not shown</h2>
        {#each report.skipped as s}
          <p class="skipped"><span class="code">{fileName(s.path)}</span> <small>{s.reason}</small></p>
        {/each}
      {/if}
    </aside>

    {#if change}
      <main>
        <div class="top">
          <div>
            <h2 class="headline">{heading[0]}</h2>
            <p class="sub">{heading[1]}</p>
          </div>
          <button class="mark" onclick={() => toggleRead(selected)}>
            {read.has(selected) ? 'Mark as unread' : 'Mark as read'}
          </button>
        </div>

        <div class={['panes', { single: !change.before.length || !change.after.length }]}>
          {#if change.before.length}
            <div class="side">
              {#each change.before as r}
                <RegionPane region={r} rev="base" caption={`Before, ${fileName(r.path)}`} tone={tone ? 'moved' : 'removed'} {wholeFile} />
              {/each}
            </div>
          {/if}
          {#if change.after.length}
            <div class="side">
              {#each change.after as r}
                <RegionPane region={r} rev="head" caption={`After, ${fileName(r.path)}`} tone={tone ? 'moved' : 'added'} {wholeFile} />
              {/each}
            </div>
          {/if}
        </div>

        <section class="facts">
          <h3>What to know</h3>
          {#each facts(change) as f}
            <div class="fact"><b>{f.head}</b><span>{f.text}</span></div>
          {/each}
        </section>
        <p class="keys">j / k next and previous · f item or whole file ({wholeFile ? 'whole file' : 'item'}) · m mark as read</p>
      </main>
    {/if}
  </div>
{/if}

<style>
  .sky {
    height: 96px;
    background: var(--sky);
    display: flex;
    align-items: center;
    gap: 32px;
    padding: 0 28px;
  }
  .title { flex: 1; min-width: 0; }
  h1 { font-size: 18px; margin: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .title p { margin: 2px 0 0; font-size: 14px; }
  .lanterns { display: flex; gap: 8px; flex-wrap: wrap; max-width: 40vw; max-height: 72px; overflow: hidden; }
  .lantern {
    width: 16px; height: 22px; border-radius: 8px; border: 2px solid var(--ink-soft);
    background: var(--code); padding: 0;
  }
  .lantern.lit { background: #f6c445; border-color: #c4532f; }
  .lantern.current { outline: 2px solid var(--action); outline-offset: 2px; }
  .progress { font-weight: 700; white-space: nowrap; }

  .layout { display: grid; grid-template-columns: 260px 1fr; gap: 24px; padding: 20px 28px; }
  aside h2 { font-size: 15px; margin: 18px 0 6px 12px; }
  aside h2:first-child { margin-top: 4px; }
  .item {
    display: grid; grid-template-columns: 1fr auto; width: 100%; text-align: left;
    background: none; border: 0; border-radius: 12px; padding: 8px 12px;
  }
  .item small { grid-column: 1; color: var(--ink-soft); font-size: 13px; }
  .item .tick { grid-row: 1 / 3; grid-column: 2; align-self: center; color: #2c6b35; }
  .item.active { background: var(--selected); }
  .skipped { margin: 4px 12px; }
  .skipped small { color: var(--ink-soft); }

  main { min-width: 0; }
  .top { display: flex; justify-content: space-between; align-items: flex-start; gap: 16px; }
  .headline { font-size: 22px; margin: 0; }
  .sub { margin: 2px 0 16px; }
  .mark {
    border: 1.5px solid var(--action); color: var(--action); background: none;
    border-radius: 999px; padding: 10px 22px; font-weight: 700; white-space: nowrap;
  }
  .panes { display: grid; grid-template-columns: 1fr 1fr; gap: 24px; }
  .panes.single { grid-template-columns: 1fr; }
  .side { display: flex; flex-direction: column; gap: 16px; min-width: 0; }
  .facts { margin-top: 24px; max-width: 720px; }
  .facts h3 { font-size: 16px; margin: 0 0 6px; }
  .fact { display: grid; grid-template-columns: 120px 1fr; gap: 12px; padding: 10px 0; border-top: 1px solid var(--line); }
  .keys { color: var(--ink-soft); font-size: 13px; margin-top: 24px; }
  .loading, .error { padding: 28px; }
</style>
