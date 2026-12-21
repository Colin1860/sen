<script lang="ts">
  // The page: which view is on screen, the review loaded from the server, its read marks,
  // the theme and the keyboard. Each view is its own component.
  import {
    checkout as loadCheckout,
    clearCache,
    definition,
    marks as loadMarks,
    openInEditor,
    openReview,
    prefs as loadPrefs,
    report as loadReport,
    savePrefs,
    setMark,
    type Checkout,
    type Definition,
    type ItemRef,
    type Note,
    type Report,
    type Rev,
  } from './api';
  import Browser from './Browser.svelte';
  import ChangeList from './ChangeList.svelte';
  import ChangeView from './ChangeView.svelte';
  import FilePeek from './FilePeek.svelte';
  import DefinitionPicker from './DefinitionPicker.svelte';
  import Header from './Header.svelte';
  import Home from './Home.svelte';
  import Toast from './Toast.svelte';
  import NotesView from './NotesView.svelte';
  import { setMonacoTheme } from './monaco';
  import * as nav from './nav';
  import { placed, sideOf } from './notes';
  import { notes } from './notes.svelte';
  import { reportError, showNotice } from './notice.svelte';
  import { inOrder } from './review';
  import { apply, resolve, type Theme, type ThemeChoice } from './themes';

  let report = $state<Report | null>(null);
  let error = $state<string | null>(null);
  // Set once the first load finished: with no review open, the dashboard shows.
  let loaded = $state(false);

  // Where we are lives in the URL fragment next to the token (see nav.ts).
  const start = nav.read();
  let view = $state<nav.View>(start);
  let selected = $state(start.kind === 'review' ? start.change : 0);

  function navigate(v: nav.View, push = true) {
    view = v;
    if (v.kind === 'review') selected = v.change;
    nav.write(v, push);
  }

  function onHistory() {
    view = nav.read();
    if (view.kind === 'review') selected = view.change;
  }

  let wholeFile = $state(false);
  // Read marks, by change index. Kept in sen's local store across runs, unless it could not
  // be opened (`saved` false).
  let read = $state<Set<number>>(new Set());
  let saved = $state(true);
  let finished = $state(false);

  // Theme: "follow the day" is resolved when the review opens, never in the middle of it.
  let choice = $state<ThemeChoice>('day');
  let theme = $state<Theme>(resolve('day'));

  $effect(() => {
    apply(theme);
    setMonacoTheme(theme.tokens);
  });

  loadPrefs()
    .then((p) => {
      choice = p.theme ?? 'day';
      theme = resolve(choice);
    })
    .catch(() => {});

  function chooseTheme(c: ThemeChoice) {
    choice = c;
    theme = resolve(c);
    savePrefs({ theme: c });
  }

  /** Loads the review open on the server, with its read marks and notes. */
  async function load() {
    try {
      const r = await loadReport();
      if (r) {
        const m = await loadMarks().catch(() => ({ saved: false, read: [] as string[] }));
        const ids = new Set(m.read);
        read = new Set(r.change_ids.flatMap((id, i) => (ids.has(id) ? [i] : [])));
        saved = m.saved;
      } else {
        read = new Set();
        if (view.kind !== 'home') navigate({ kind: 'home' }, false);
      }
      report = r;
      error = null;
      await notes.load(r);
    } catch (e) {
      error = String(e);
    }
    loaded = true;
  }
  load();

  /** From the dashboard: open a past review at its latest version. */
  async function switchTo(id: number): Promise<string | null> {
    const err = await openReview(id);
    if (err) return err;
    clearCache();
    finished = false;
    wholeFile = false;
    await load();
    refreshCheckout();
    navigate({ kind: 'review', change: firstUnread() });
    return null;
  }

  // Your own checkout, for "Open in VS Code". Checked again when you come back to the tab,
  // since you may have switched branches meanwhile.
  let checkout = $state<Checkout | null>(null);
  const refreshCheckout = () => loadCheckout().then((c) => (checkout = c)).catch(() => {});
  refreshCheckout();

  const edit = (path: string, line: number) => openInEditor(path, line).then(reportError);

  const ordered = $derived(inOrder(report));
  const change = $derived(report?.changes[selected]);
  const total = $derived(report?.changes.length ?? 0);

  /** The first change not read yet, in sidebar order; else the first. */
  function firstUnread(): number {
    return (ordered.find(([, i]) => !read.has(i)) ?? ordered[0])?.[1] ?? 0;
  }

  /** Stepping through changes replaces the history entry; coming from elsewhere adds one. */
  // An unchanged file picked in the review's file tree, shown in place of the change.
  let peek = $state<string | null>(null);

  // The change scrolls on its own, next to the list; each one starts at its top.
  let content = $state<HTMLDivElement>();
  $effect(() => {
    void [selected, peek, finished];
    content?.scrollTo({ top: 0 });
  });

  function select(i: number) {
    peek = null;
    wholeFile = false;
    finished = false;
    navigate({ kind: 'review', change: i }, view.kind !== 'review');
  }

  function browse(rev: Rev, path: string | null = null, line: number | null = null) {
    navigate({ kind: 'browse', rev, path, line });
  }

  function step(d: number) {
    const pos = ordered.findIndex(([, i]) => i === selected);
    const next = ordered[pos + d];
    if (next) select(next[1]);
  }

  function toggleRead(i: number) {
    const s = new Set(read);
    const marking = !s.has(i);
    if (marking) s.add(i);
    else s.delete(i);
    read = s;
    if (report) setMark(report.change_ids[i], marking).then(reportError);
    if (!marking) return;
    if (s.size === total) {
      finished = true;
      return;
    }
    // On to the next unread change, in sidebar order.
    const pos = ordered.findIndex(([, j]) => j === i);
    const next = [...ordered.slice(pos + 1), ...ordered.slice(0, pos)].find(([, j]) => !s.has(j));
    if (next) select(next[1]);
  }

  function reviewAgain() {
    if (report) for (const i of read) setMark(report.change_ids[i], false).then(reportError);
    read = new Set();
    finished = false;
    if (ordered[0]) select(ordered[0][1]);
  }

  /** Definitions to choose from: several, or found by name only. */
  let choices = $state<{ rev: Rev; name: string; def: Definition } | null>(null);

  /** Jumps only to a resolved definition; lists the rest. */
  async function goToDefinition(rev: Rev, path: string, line: number, name: string) {
    choices = null;
    let def: Definition;
    try {
      def = await definition(rev, path, line, name);
    } catch (e) {
      showNotice(`Could not look up ${name}: ${e}`);
      return;
    }
    const [only] = def.targets;
    if (def.found === 'exact' && only) browse(rev, only.path, only.start);
    else if (def.found === 'external') showNotice(`${name} is defined outside this repository.`);
    else if (def.found === 'nothing' && def.why === 'runtime value') showNotice(`${name} is a local variable or parameter.`);
    else if (def.found === 'nothing')
      showNotice(`No definition of ${name} in this repository${def.why ? `; sen could not resolve it (${def.why})` : ''}.`);
    else choices = { rev, name, def };
  }

  function pick(t: ItemRef) {
    const rev = choices?.rev ?? 'head';
    choices = null;
    browse(rev, t.path, t.start);
  }

  /** The change showing a note's code, else the file in the browser. */
  function show(n: Note) {
    const p = placed(n);
    if (!p) return;
    const i = notes.change.get(n.id) ?? -1;
    if (i >= 0) select(i);
    else browse(sideOf(n), p.path, p.start);
  }

  /** `n` outside the code: a note on the change's first changed lines. */
  function noteOnChange() {
    const [r, side] = change?.after[0] ? [change.after[0], 'head' as const] : [change?.before[0], 'base' as const];
    if (r) notes.start({ side, path: r.path, ...(r.changed[0] ?? r.item) });
  }

  function onKey(e: KeyboardEvent) {
    if (view.kind === 'browse' && e.key === 'Escape' && !(e.target instanceof HTMLInputElement)) {
      e.preventDefault();
      navigate({ kind: 'review', change: selected });
      return;
    }
    if (view.kind !== 'review' || notes.draft) return;
    if (e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement) return;
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (peek && e.key === 'Escape') {
      e.preventDefault();
      peek = null;
      return;
    }
    const keys: Record<string, () => void> = {
      j: () => step(1),
      k: () => step(-1),
      f: () => (wholeFile = !wholeFile),
      m: () => toggleRead(selected),
      b: () => browse('head'),
      n: noteOnChange,
    };
    const run = keys[e.key];
    if (run) {
      e.preventDefault();
      run();
    }
  }
</script>

<svelte:window onkeydown={onKey} onpopstate={onHistory} onfocus={refreshCheckout} />

<Header
  {report}
  {view}
  {selected}
  {read}
  {saved}
  {theme}
  {choice}
  onnavigate={(v) => navigate(v)}
  onchoose={chooseTheme}
/>
<Toast />
{#if choices}
  <DefinitionPicker name={choices.name} def={choices.def} onpick={pick} onclose={() => (choices = null)} />
{/if}

{#if error}
  <p class="message">Could not load the review: {error}</p>
{:else if !loaded}
  <p class="message">Loading…</p>
{:else if view.kind === 'home' || !report}
  <Home onopen={switchTo} onclosed={load} />
{:else if view.kind === 'notes'}
  <NotesView {report} onshow={show} />
{:else if view.kind === 'browse'}
  <Browser
    {report}
    rev={view.rev}
    path={view.path}
    line={view.line}
    onnavigate={navigate}
    onback={() => navigate({ kind: 'review', change: selected })}
    {checkout}
    onedit={edit}
    ondefinition={goToDefinition}
  />
{:else if total === 0}
  <p class="message">Nothing changed between these commits.</p>
{:else}
  <div class="layout">
    <ChangeList {report} {ordered} selected={finished ? null : selected} {read} onselect={select} onpeek={(path) => (peek = path)} {peek} />
    <div class="content" bind:this={content}>
    {#if peek}
      <FilePeek
        path={peek}
        onback={() => (peek = null)}
        onbrowse={(rev, path) => {
          peek = null;
          browse(rev, path);
        }}
        ondefinition={goToDefinition}
      />
    {:else if finished}
      <main>
        <section class="closing">
          <div class="scene" role="img" aria-label="Every change read">{@html theme.art.closing}</div>
          <div class="closing-text">
            <div>
              <h2>{theme.closing}</h2>
              <p>All {total} changes read.</p>
            </div>
            <button class="btn-ink" onclick={reviewAgain}>Review again</button>
          </div>
        </section>
      </main>
    {:else if change}
      <ChangeView
        {report}
        {change}
        index={selected}
        read={read.has(selected)}
        {wholeFile}
        {checkout}
        {theme}
        ontoggleread={() => toggleRead(selected)}
        onbrowse={browse}
        onedit={edit}
        ondefinition={goToDefinition}
      />
    {/if}
    </div>
  </div>
{/if}

<style>
  /* The list and the change scroll separately, below the header (96px). */
  .layout { display: grid; grid-template-columns: 252px minmax(0, 1fr); gap: 12px; height: calc(100vh - 96px); }
  .content { min-width: 0; overflow-y: auto; padding: 20px 28px 40px 12px; }
  .message { padding: 28px; }
  main { min-width: 0; }
  .closing { background: var(--paper); border-radius: 14px; overflow: hidden; max-width: 720px; }
  .scene :global(svg) { display: block; width: 100%; height: auto; aspect-ratio: 1100 / 380; }
  .closing-text { display: flex; justify-content: space-between; align-items: center; gap: 16px; padding: 24px 32px; }
  .closing-text h2 { margin: 0; font-size: 24px; }
  .closing-text p { margin: 2px 0 0; }
</style>
