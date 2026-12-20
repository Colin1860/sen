<script lang="ts">
  import CodePane from './CodePane.svelte';
  import TreeDir from './TreeDir.svelte';
  import { file, fileList, search, type Checkout, type GrepHit, type Lines, type Report, type Rev } from './api';
  import CheckoutNote from './CheckoutNote.svelte';
  import { tree, type View } from './nav';

  type Props = {
    report: Report;
    rev: Rev;
    path: string | null;
    line: number | null;
    onnavigate: (v: View, push: boolean) => void;
    onback: () => void;
    checkout: Checkout | null;
    onedit: (path: string, line: number) => void;
  };
  let { report, rev, path, line, onnavigate, onback, checkout, onedit }: Props = $props();

  const go = (v: { rev?: Rev; path?: string | null; line?: number | null }, push = true) =>
    onnavigate({ kind: 'browse', rev: v.rev ?? rev, path: v.path === undefined ? path : v.path, line: v.line ?? null }, push);

  const short = (r: Rev) => (r === 'base' ? report.base : report.head).slice(0, 8);

  // File list per version, loaded once.
  let lists = $state<Partial<Record<Rev, string[]>>>({});
  $effect(() => {
    const r = rev;
    if (!lists[r]) fileList(r).then((l) => (lists = { ...lists, [r]: l }));
  });
  const paths = $derived(lists[rev] ?? []);
  const root = $derived(tree(paths));

  // Folders on the way to the open file start open.
  let open = $state<Set<string>>(new Set());
  $effect(() => {
    if (!path) return;
    const parts = path.split('/').slice(0, -1);
    const next = new Set(open);
    parts.forEach((_, i) => next.add(parts.slice(0, i + 1).join('/')));
    if (next.size !== open.size) open = next;
  });
  function toggle(dir: string) {
    const next = new Set(open);
    next.has(dir) ? next.delete(dir) : next.add(dir);
    open = next;
  }

  // Lines this review changed, so they stand out while browsing too.
  const changedHere = $derived.by(() => {
    const out: Lines[] = [];
    for (const c of report.changes) {
      for (const r of rev === 'base' ? c.before : c.after) if (r.path === path) out.push(...r.changed);
    }
    return out;
  });
  const changedFiles = $derived(
    new Set(report.changes.flatMap((c) => (rev === 'base' ? c.before : c.after).map((r) => r.path))),
  );

  let text = $state<string | null | undefined>(undefined);
  $effect(() => {
    const [r, p] = [rev, path];
    text = undefined;
    if (p) file(r, p).then((t) => {
      if (r === rev && p === path) text = t;
    }).catch(() => (text = null));
  });

  // Find a file by name.
  let filter = $state('');
  const matches = $derived.by(() => {
    const f = filter.trim().toLowerCase();
    if (!f) return [];
    return paths.filter((p) => p.toLowerCase().includes(f)).slice(0, 200);
  });

  // Search inside files, at the version on screen.
  let query = $state('');
  let searched = $state<{ q: string; rev: Rev; hits: GrepHit[]; truncated: boolean } | null>(null);
  let searching = $state(false);
  let searchBox: HTMLInputElement;
  async function runSearch(e: SubmitEvent) {
    e.preventDefault();
    const q = query.trim();
    if (!q) return;
    searching = true;
    try {
      const r = await search(rev, q);
      searched = { q, rev, ...r };
    } finally {
      searching = false;
    }
  }
  const byFile = $derived.by(() => {
    const m = new Map<string, GrepHit[]>();
    for (const h of searched?.hits ?? []) m.set(h.path, [...(m.get(h.path) ?? []), h]);
    return [...m];
  });

  function onKey(e: KeyboardEvent) {
    if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) {
      if (e.key === 'Escape') (e.target as HTMLElement).blur();
      return;
    }
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === '/') {
      e.preventDefault();
      searchBox.focus();
    } else if (e.key === 'v') go({ rev: rev === 'base' ? 'head' : 'base', line });
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="browse">
  <aside>
    <div class="versions" role="group" aria-label="Version">
      {#each ['base', 'head'] as const as r}
        <button class={['version', r]} aria-pressed={rev === r} onclick={() => go({ rev: r, line })}>
          {r === 'base' ? 'Before' : 'After'} <code>{short(r)}</code>
        </button>
      {/each}
    </div>

    <form onsubmit={runSearch}>
      <input bind:this={searchBox} bind:value={query} placeholder="Search text in all files  ( / )" aria-label="Search text in all files" />
    </form>
    {#if searching}
      <p class="note">Searching…</p>
    {:else if searched}
      <div class="results">
        <p class="note">
          {searched.hits.length}{searched.truncated ? '+' : ''} lines with “{searched.q}” {searched.rev === 'base' ? 'before' : 'after'}
          <button class="link" onclick={() => (searched = null)}>clear</button>
        </p>
        {#if searched.rev !== rev}
          <p class="note">These results are for the other version.</p>
        {/if}
        {#each byFile as [p, hits] (p)}
          <p class="hitfile">{p}</p>
          {#each hits as h (h.line)}
            <button class="hit" onclick={() => go({ rev: searched!.rev, path: p, line: h.line })}>
              <span class="ln">{h.line}</span><span class="text">{h.text.trim()}</span>
            </button>
          {/each}
        {/each}
      </div>
    {/if}

    <input class="filter" bind:value={filter} placeholder="Find a file by name" aria-label="Find a file by name" />
    <nav class="tree" aria-label="Files">
      {#if filter.trim()}
        {#each matches as p (p)}
          <button class={['match', { on: p === path }]} onclick={() => go({ path: p })}>{p}</button>
        {:else}
          <p class="note">No file name contains “{filter.trim()}”.</p>
        {/each}
      {:else if !lists[rev]}
        <p class="note">Loading files…</p>
      {:else}
        <TreeDir node={root} {open} current={path} changed={changedFiles} ontoggle={toggle} onopen={(p) => go({ path: p })} />
      {/if}
    </nav>
  </aside>

  <main>
    <div class="bar">
      <button class="outline" onclick={onback}>Back to review</button>
      {#if path}
        <h2 class="code">{path}</h2>
      {/if}
      {#if path && rev === 'head' && text}
        <button class="outline" onclick={() => onedit(path!, line ?? 1)}>Open in VS Code</button>
      {/if}
      <span class={['badge', rev]}>{rev === 'base' ? 'Before' : 'After'} · {short(rev)}</span>
    </div>
    {#if path && rev === 'head'}
      <CheckoutNote {checkout} {path} reviewHead={report.head} />
    {/if}
    <section class="file">
      {#if !path}
        <p class="note big">Pick a file on the left, or search with <kbd>/</kbd>. <kbd>v</kbd> switches between before and after.</p>
      {:else if text === undefined}
        <p class="note big">Loading…</p>
      {:else if text === null}
        <p class="note big">
          {path} does not exist {rev === 'base' ? 'before' : 'after'} this change, or is not a text file.
          <button class="link" onclick={() => go({ rev: rev === 'base' ? 'head' : 'base' })}>
            Open the {rev === 'base' ? 'after' : 'before'} version
          </button>
        </p>
      {:else}
        {#key `${rev}:${path}`}
          <CodePane
            {path}
            {text}
            firstLine={1}
            highlights={changedHere}
            tone={rev === 'base' ? 'removed' : 'added'}
            fill
            target={line ?? undefined}
          />
        {/key}
      {/if}
    </section>
  </main>
</div>

<style>
  .browse { display: grid; grid-template-columns: 300px 1fr; gap: 20px; padding: 20px 28px 20px 12px; height: calc(100vh - 96px); }
  aside { display: flex; flex-direction: column; gap: 10px; min-height: 0; }
  .versions { display: flex; gap: 6px; }
  .version { flex: 1; border: 1.5px solid var(--hair); background: none; border-radius: 10px; padding: 6px 8px; font-size: 14px; color: var(--ink); }
  .version[aria-pressed='true'].base { background: var(--del); border-color: var(--border); font-weight: 700; }
  .version[aria-pressed='true'].head { background: var(--add); border-color: var(--border); font-weight: 700; }
  .version code { font-size: 12px; color: var(--sub); }
  input {
    width: 100%; border: 1.5px solid var(--hair); border-radius: 10px; padding: 8px 10px;
    background: var(--paper); color: var(--ink); font: inherit; font-size: 14px;
  }
  .results { max-height: 40vh; overflow: auto; border-bottom: 1px solid var(--hair2); padding-bottom: 6px; }
  .hitfile { margin: 8px 0 2px; font-family: var(--font-code); font-size: 12px; color: var(--sub); }
  .hit {
    display: flex; gap: 8px; width: 100%; border: 0; background: none; text-align: left; padding: 2px 6px;
    border-radius: 6px; font-family: var(--font-code); font-size: 12.5px; color: var(--ink);
  }
  .hit:hover { background: var(--hover); }
  .hit .ln { color: var(--ln); min-width: 32px; text-align: right; }
  .hit .text { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tree { flex: 1; overflow: auto; margin-left: -12px; }
  .match {
    display: block; width: 100%; border: 0; background: none; text-align: left; padding: 3px 8px 3px 20px;
    border-radius: 6px; font-family: var(--font-code); font-size: 13px; color: var(--ink);
    white-space: nowrap; overflow: hidden; text-overflow: ellipsis; direction: rtl;
  }
  .match:hover { background: var(--hover); }
  .match.on { background: var(--paper); font-weight: 700; }
  .note { color: var(--sub); font-size: 13px; margin: 4px 0; }
  .note.big { font-size: 15px; padding: 20px; }
  .link { border: 0; background: none; padding: 0; color: var(--action); text-decoration: underline; font-size: inherit; }

  main { display: flex; flex-direction: column; min-width: 0; min-height: 0; gap: 12px; }
  .bar { display: flex; align-items: center; gap: 14px; }
  .bar h2 { font-size: 16px; margin: 0; flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  .badge { border-radius: 999px; padding: 4px 12px; font-size: 13px; font-weight: 700; white-space: nowrap; border: 1px solid var(--border); }
  .badge.base { background: var(--del); }
  .badge.head { background: var(--add); }
  .outline {
    border: 1.5px solid var(--ink); color: var(--ink); background: none;
    border-radius: 999px; padding: 7px 16px; font-weight: 700; white-space: nowrap;
  }
  .file { flex: 1; min-height: 0; background: var(--paper); border-radius: 14px; overflow: hidden; }
  kbd { font-family: var(--font-code); border: 1px solid var(--hair); border-radius: 4px; padding: 0 4px; }
</style>
