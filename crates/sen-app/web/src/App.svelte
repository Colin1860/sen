<script lang="ts">
  import {
    checkout as loadCheckout,
    clearCache,
    openReview,
    marks as loadMarks,
    setMark,
    openInEditor,
    prefs as loadPrefs,
    report as loadReport,
    savePrefs,
    notes as loadNotes,
    addNote,
    type Change,
    type Checkout,
    type Lines,
    type Note,
    type NoteLines,
    type Region,
    type Report,
  } from './api';
  import NoteCard from './NoteCard.svelte';
  import CheckoutNote from './CheckoutNote.svelte';
  import { facts, fileName, groupOf, groupTitles, headline, name, subtitle, type Group } from './words';
  import { apply, resolve, type Theme, type ThemeChoice } from './themes';
  import { setMonacoTheme } from './monaco';
  import RegionPane from './RegionPane.svelte';
  import Lantern from './Lantern.svelte';
  import ThemePicker from './ThemePicker.svelte';
  import Browser from './Browser.svelte';
  import Home from './Home.svelte';
  import * as nav from './nav';

  let report = $state<Report | null>(null);
  let error = $state<string | null>(null);
  // Set once the first load finished: with no review open, the dashboard shows.
  let loaded = $state(false);

  // Where we are lives in the URL fragment next to the token (see nav.ts).
  const start = nav.read();
  let view = $state<nav.View>(start);
  let selected = $state(start.kind === 'review' ? start.change : 0);

  function navigate(v: nav.View, push: boolean) {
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
  let quiet = $state(false);
  let theme = $state<Theme>(resolve('day'));

  $effect(() => {
    apply(theme);
    setMonacoTheme(theme.tokens);
  });

  loadPrefs()
    .then((p) => {
      choice = p.theme ?? 'day';
      quiet = p.quiet;
      theme = resolve(choice);
    })
    .catch(() => {});
  /** Loads the review open on the server, with its read marks. */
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
      await refreshNotes();
    } catch (e) {
      error = String(e);
    }
    loaded = true;
  }
  load();

  // Your notes on this review, each placed on the version on screen by the server.
  let noteList = $state<Note[]>([]);
  let notesSaved = $state(false);
  async function refreshNotes() {
    try {
      const n = await loadNotes();
      noteList = n.notes;
      notesSaved = n.saved;
    } catch (e) {
      showNotice(String(e));
    }
  }
  const noteDone = (err: string | null) => {
    if (err) showNotice(err);
    refreshNotes();
  };
  const openNotes = $derived(noteList.filter((n) => n.state === 'open').length);

  // A note being written: on lines (`at`), or on the whole review (`at` null).
  let draft = $state<{ at: NoteLines | null } | null>(null);
  let draftText = $state('');
  let savingNote = $state(false);

  function startNote(at: NoteLines | null) {
    if (!notesSaved) return showNotice('Notes cannot be kept: this review is not in sen’s store.');
    draft = { at };
    draftText = '';
  }

  async function saveNote() {
    if (!draft || !draftText.trim()) return;
    savingNote = true;
    const err = await addNote(draftText, draft.at);
    savingNote = false;
    if (err) return showNotice(err);
    draft = null;
    await refreshNotes();
  }

  function onDraftKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) saveNote();
    if (e.key === 'Escape') draft = null;
  }

  const sideOf = (n: Note): 'base' | 'head' => (n.anchor?.side === 'before' ? 'base' : 'head');
  /** Where a note is on the version on screen, unless it was not found. */
  const placed = (n: Note): (Lines & { path: string }) | null =>
    n.place && n.place.status !== 'lost' ? n.place : null;
  const overlaps = (a: Lines, b: Lines) => a.start <= b.end && b.start <= a.end;

  /** Notes on a region's code, on its side. With `all`, anywhere in its file. */
  function notesIn(r: Region, rev: 'base' | 'head', all = false): Note[] {
    return noteList.filter((n) => {
      const p = placed(n);
      return p && sideOf(n) === rev && p.path === r.path && (all || overlaps(p, r.item));
    });
  }
  const notedLines = (r: Region, rev: 'base' | 'head') =>
    notesIn(r, rev, wholeFile).map((n) => placed(n)!).map(({ start, end }) => ({ start, end }));

  /**
   * The change a note belongs to: of the regions on its side around its lines (where it is
   * now, or where it was written if not found), one whose changed lines it touches, then the
   * smallest. -1 if none.
   */
  function changeOf(n: Note): number {
    const at = placed(n) ?? n.anchor;
    if (!report || !at) return -1;
    const rev = sideOf(n);
    let best = -1;
    let score = Infinity;
    report.changes.forEach((c, i) => {
      for (const r of rev === 'base' ? c.before : c.after) {
        if (r.path !== at.path || !overlaps(at, r.item)) continue;
        const s = (r.changed.some((l) => overlaps(l, at)) ? 0 : 1e9) + (r.item.end - r.item.start);
        if (s < score) [best, score] = [i, s];
      }
    });
    return best;
  }
  const noteChange = $derived(new Map(noteList.map((n) => [n.id, changeOf(n)])));
  const notesOf = (i: number) => noteList.filter((n) => noteChange.get(n.id) === i);

  /** The change showing a note's code, else the file in the browser. */
  function jump(n: Note) {
    const p = placed(n);
    if (!p) return;
    const i = noteChange.get(n.id) ?? -1;
    if (i >= 0) select(i);
    else browse(sideOf(n), p.path, p.start);
  }

  /** All notes as markdown, for pasting into GitLab or a message. */
  async function copyNotes() {
    if (!report) return;
    const lines = (s: number, e: number) => (s === e ? `${s}` : `${s}-${e}`);
    const out = [`## Notes on ${report.title}`, ''];
    if (report.mr) out.push(report.mr.web_url, '');
    for (const n of noteList) {
      const p = placed(n);
      const a = n.anchor;
      let where = 'Overall';
      if (a && p) where = `\`${p.path}:${lines(p.start, p.end)}\`${sideOf(n) === 'base' ? ' (before)' : ''}`;
      else if (a) where = `\`${a.path}:${lines(a.start, a.end)}\` at ${a.side} of an older version (code not found now)`;
      const body = n.body.replace(/\n/g, '\n  ');
      out.push(`- ${n.state === 'done' ? '~~' : ''}${where}${n.state === 'done' ? '~~ (done)' : ''}: ${body}`);
    }
    try {
      await navigator.clipboard.writeText(out.join('\n') + '\n');
      showNotice(`Copied ${noteList.length} ${noteList.length === 1 ? 'note' : 'notes'} as markdown.`);
    } catch (e) {
      showNotice(`Could not copy: ${e}`);
    }
  }

  /** From the dashboard: open a past review at its latest version. */
  async function switchTo(id: number): Promise<string | null> {
    const err = await openReview(id);
    if (err) return err;
    clearCache();
    finished = false;
    wholeFile = false;
    await load();
    refreshCheckout();
    navigate({ kind: 'review', change: firstUnread() }, true);
    return null;
  }

  /** The first change not read yet, in sidebar order; else the first. */
  function firstUnread(): number {
    return (ordered.find(([, i]) => !read.has(i)) ?? ordered[0])?.[1] ?? 0;
  }

  // Your own checkout, for "Open in VS Code". Checked again when you come back to the tab,
  // since you may have switched branches meanwhile.
  let checkout = $state<Checkout | null>(null);
  const refreshCheckout = () => loadCheckout().then((c) => (checkout = c)).catch(() => {});
  refreshCheckout();

  let notice = $state<string | null>(null);
  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  function showNotice(text: string) {
    notice = text;
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => (notice = null), 8000);
  }

  async function edit(path: string, line: number) {
    const err = await openInEditor(path, line);
    if (err) showNotice(err);
  }

  function chooseTheme(c: ThemeChoice) {
    choice = c;
    theme = resolve(c);
    savePrefs({ theme: c, quiet });
  }

  function toggleQuiet() {
    quiet = !quiet;
    savePrefs({ theme: choice, quiet });
  }

  const groups: Group[] = ['reading', 'moved', 'looks'];
  const ordered = $derived(
    report ? groups.flatMap((g) => report!.changes.map((c, i) => [c, i] as const).filter(([c]) => groupOf(c) === g)) : [],
  );
  const inGroup = (g: Group) => ordered.filter(([c]) => groupOf(c) === g);
  const change = $derived(report?.changes[selected]);
  const heading = $derived(change ? headline(change) : ['', '']);
  const total = $derived(report?.changes.length ?? 0);
  // Lanterns stay readable up to this many changes; past it a progress bar stands in.
  const MAX_LANTERNS = 24;

  /** Stepping through changes replaces the history entry; coming from the browser adds one. */
  function select(i: number) {
    wholeFile = false;
    finished = false;
    navigate({ kind: 'review', change: i }, view.kind !== 'review');
  }

  function browse(rev: 'base' | 'head', path: string | null = null, line: number | null = null) {
    navigate({ kind: 'browse', rev, path, line }, true);
  }

  function step(d: number) {
    const pos = ordered.findIndex(([, i]) => i === selected);
    const next = ordered[pos + d];
    if (next) select(next[1]);
  }

  function toggleRead(i: number) {
    const s = new Set(read);
    const marking = !s.has(i);
    marking ? s.add(i) : s.delete(i);
    read = s;
    if (report) setMark(report.change_ids[i], marking).catch((e) => showNotice(String(e)));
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
    if (report) for (const i of read) setMark(report.change_ids[i], false).catch((e) => showNotice(String(e)));
    read = new Set();
    finished = false;
    if (ordered[0]) select(ordered[0][1]);
  }

  function onKey(e: KeyboardEvent) {
    if (view.kind !== 'review' || draft) return;
    if (e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement) return;
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === 'j') step(1);
    else if (e.key === 'k') step(-1);
    else if (e.key === 'f') wholeFile = !wholeFile;
    else if (e.key === 'm') toggleRead(selected);
    else if (e.key === 'b') browse('head');
    else if (e.key === 'n' && change) {
      e.preventDefault();
      const [r, side] = change.after[0] ? [change.after[0], 'head' as const] : [change.before[0], 'base' as const];
      if (r) startNote({ side, path: r.path, ...(r.changed[0] ?? r.item) });
    }
  }

  const crosses = (c: Change) =>
    (c.verdict.kind === 'Moved' || c.verdict.kind === 'Reordered') && c.before.length > 0 && c.after.length > 0;
  const tone = (c: Change) =>
    ['Moved', 'MovedEdited', 'Reordered', 'Renamed', 'Cosmetic'].includes(c.verdict.kind);
</script>

<svelte:window onkeydown={onKey} onpopstate={onHistory} onfocus={refreshCheckout} />

<header class="sky">
  {#if !quiet}<div class="art" aria-hidden="true">{@html theme.art.header}</div>{/if}
  <div class="title">
    <h1>{view.kind === 'home' || !report ? 'Chihiro' : report.title}</h1>
    {#if view.kind === 'home' || !report}
      <p>Your reviews</p>
    {:else if report.mr}
      <p>
        by {report.mr.author} · <code>{report.mr.source_branch}</code> into <code>{report.mr.target_branch}</code> ·
        <a href={report.mr.web_url} target="_blank" rel="noreferrer noopener">GitLab</a>
      </p>
    {:else if report}
      <p>{report.base.slice(0, 10)} to {report.head.slice(0, 10)}</p>
    {/if}
  </div>
  {#if report && total > 0 && view.kind !== 'home'}
    {#if total <= MAX_LANTERNS}
      <nav class="lanterns" aria-label="Changes">
        {#each ordered as [c, i] (i)}
          <button
            class="lantern"
            title={name(c)}
            aria-label={`${name(c)}, ${read.has(i) ? 'read' : 'not read yet'}`}
            aria-current={view.kind === 'review' && i === selected && !finished}
            onclick={() => select(i)}
          >
            <Lantern {theme} {quiet} lit={read.has(i)} current={view.kind === 'review' && i === selected && !finished} />
          </button>
        {/each}
      </nav>
    {:else}
      <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax={total} aria-valuenow={read.size}>
        <div style:width={`${(read.size / total) * 100}%`}></div>
      </div>
    {/if}
    <p class="progress" title={saved ? 'Kept for next time' : 'Not saved: sen could not open its store'}>
      {read.size} of {total} read{saved ? '' : ' (not saved)'}
    </p>
  {/if}
  {#if report && view.kind === 'review'}
    <button class="pill" onclick={() => browse('head')}>Browse files</button>
  {/if}
  {#if report && view.kind !== 'home'}
    <button class="pill" aria-pressed={view.kind === 'notes'} onclick={() => navigate(view.kind === 'notes' ? { kind: 'review', change: selected } : { kind: 'notes' }, true)}>
      Notes{openNotes ? ` (${openNotes})` : ''}
    </button>
  {/if}
  {#if view.kind === 'home'}
    {#if report}
      <button class="pill" onclick={() => navigate({ kind: 'review', change: selected }, true)}>Back to review</button>
    {/if}
  {:else}
    <button class="pill" onclick={() => navigate({ kind: 'home' }, true)}>All reviews</button>
  {/if}
  <ThemePicker {choice} onchoose={chooseTheme} />
  <button class="pill" aria-pressed={quiet} onclick={toggleQuiet}>Quiet mode</button>
</header>

{#if notice}
  <div class="notice" role="alert">
    <span>{notice}</span>
    <button onclick={() => (notice = null)} aria-label="Dismiss">✕</button>
  </div>
{/if}

{#if error}
  <p class="message">Could not load the review: {error}</p>
{:else if !loaded}
  <p class="message">Loading…</p>
{:else if view.kind === 'home' || !report}
  <Home onopen={switchTo} />
{:else if view.kind === 'notes'}
  <main class="notes-view">
    <div class="top">
      <div>
        <h2 class="headline">Your notes</h2>
        <p class="sub">Private to you, kept on this computer. {openNotes} open, {noteList.length - openNotes} done.</p>
      </div>
      <div class="row">
        <button class="outline" disabled={!noteList.length} onclick={copyNotes}>Copy all as markdown</button>
        <button class="mark" onclick={() => startNote(null)}>Note on the whole review</button>
      </div>
    </div>
    {#if !notesSaved}
      <p class="message">Notes cannot be kept: this review is not in sen’s store.</p>
    {/if}
    {#if draft && !draft.at}{@render composer('On the whole review')}{/if}
    <div class="note-list">
      {#each noteList as n (n.id)}
        <NoteCard note={n} showWhere onchanged={noteDone} onjump={n.anchor ? () => jump(n) : undefined} />
      {:else}
        {#if notesSaved}<p class="sub">No notes yet. Select lines in a change and press n, or use the Note button above the code.</p>{/if}
      {/each}
    </div>
  </main>
{:else if view.kind === 'browse'}
  <Browser
    {report}
    rev={view.rev}
    path={view.path}
    line={view.line}
    onnavigate={navigate}
    onback={() => navigate({ kind: 'review', change: selected }, true)}
    {checkout}
    onedit={edit}
  />
{:else if total === 0}
  <p class="message">Nothing changed between these commits.</p>
{:else}
  <div class="layout">
    <aside>
      {#each groups as g}
        {#if inGroup(g).length}
          <h2>{groupTitles[g]}</h2>
          {#each inGroup(g) as [c, i] (i)}
            <button class={['item', { on: i === selected && !finished }]} onclick={() => select(i)}>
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

    {#if finished}
      <main>
        <section class="closing">
          {#if !quiet}<div class="scene" role="img" aria-label="All lanterns lit">{@html theme.art.closing}</div>{/if}
          <div class="closing-text">
            <div>
              <h2>{quiet ? 'All changes read.' : theme.closing}</h2>
              <p>All {total} changes read.</p>
            </div>
            <button class="outline" onclick={reviewAgain}>Review again</button>
          </div>
        </section>
      </main>
    {:else if change}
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

        <div
          class={[
            'panes',
            { single: !change.before.length || !change.after.length, 'with-crossing': crosses(change) && !quiet },
          ]}
        >
          {#if change.before.length}
            <div class="side">
              {#each change.before as r}
                <RegionPane region={r} rev="base" caption={`Before, ${fileName(r.path)}`} tone={tone(change) ? 'moved' : 'removed'} {wholeFile} onopen={() => browse('base', r.path, r.item.start)} noted={notedLines(r, 'base')} onnote={(l) => startNote({ side: 'base', path: r.path, ...l })} />
              {/each}
            </div>
          {/if}
          {#if crosses(change) && !quiet}
            {#key selected}
              <div class="crossing" role="img" aria-label={theme.crossingLabel}>{@html theme.art.crossing}</div>
            {/key}
          {/if}
          {#if change.after.length}
            <div class="side">
              {#each change.after as r}
                <RegionPane region={r} rev="head" caption={`After, ${fileName(r.path)}`} tone={tone(change) ? 'moved' : 'added'} {wholeFile} onopen={() => browse('head', r.path, r.item.start)} onedit={() => edit(r.path, (r.changed[0] ?? r.item).start)} noted={notedLines(r, 'head')} onnote={(l) => startNote({ side: 'head', path: r.path, ...l })} />
              {/each}
            </div>
          {/if}
        </div>

        {#if change.after.length}
          <div class="checkout"><CheckoutNote {checkout} path={change.after[0].path} reviewHead={report.head} /></div>
        {/if}

        {#if (draft && draft.at) || notesOf(selected).length}
          <section class="your-notes">
            <h3>Your notes</h3>
            {#if draft && draft.at}
              {@render composer(`${draft.at.side === 'base' ? 'Before' : 'After'}, ${fileName(draft.at.path)} ${draft.at.start === draft.at.end ? `line ${draft.at.start}` : `lines ${draft.at.start}–${draft.at.end}`}`)}
            {/if}
            {#each notesOf(selected) as n (n.id)}
              <NoteCard note={n} showWhere onchanged={noteDone} />
            {/each}
          </section>
        {/if}

        <section class="facts">
          <h3>What to know</h3>
          {#each facts(change) as f}
            <div class="fact"><b>{f.head}</b><span>{f.text}</span></div>
          {/each}
        </section>
        <p class="keys">j / k next and previous · f item or whole file ({wholeFile ? 'whole file' : 'item'}) · m mark as read · n note · b browse files</p>
      </main>
    {/if}
  </div>
{/if}

{#snippet composer(where: string)}
  <div class="composer">
    <p class="sub">New note · {where}</p>
    <!-- svelte-ignore a11y_autofocus -->
    <textarea bind:value={draftText} onkeydown={onDraftKey} rows="3" autofocus aria-label="New note" placeholder="What do you want to remember or ask?"></textarea>
    <div class="row">
      <button class="mark" disabled={savingNote || !draftText.trim()} onclick={saveNote}>Save note</button>
      <button class="link" onclick={() => (draft = null)}>Cancel</button>
      <span class="sub">⌘ Enter to save · Esc to cancel</span>
    </div>
  </div>
{/snippet}

<style>
  .your-notes { margin-top: 24px; max-width: 760px; display: flex; flex-direction: column; gap: 10px; }
  .your-notes h3 { font-size: 16px; margin: 0; }
  .notes-view { padding: 20px 28px 40px; max-width: 880px; }
  .note-list { display: flex; flex-direction: column; gap: 10px; margin-top: 12px; }
  .composer { background: var(--paper); border-radius: 12px; padding: 12px 16px; margin-top: 8px; }
  .composer .sub { margin: 0 0 6px; font-size: 13px; }
  .composer textarea {
    width: 100%; box-sizing: border-box; font: inherit; padding: 8px; border-radius: 8px;
    border: 1px solid var(--hair); background: var(--ground); color: var(--ink); resize: vertical;
  }
  .row { display: flex; gap: 10px; align-items: center; margin-top: 8px; flex-wrap: wrap; }
  .link { border: 0; background: none; color: var(--action); text-decoration: underline; }
  .sky {
    position: relative;
    height: 96px;
    background: var(--sky);
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 0 28px;
  }
  .art { position: absolute; inset: 0; overflow: hidden; pointer-events: none; }
  .art :global(svg) { position: absolute; inset: 0; width: 100%; height: 100%; }
  .sky > :not(.art) { position: relative; }
  .title { flex: 1 0 180px; min-width: 0; }
  h1 { font-size: 18px; margin: 0; color: var(--ht); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .title p { margin: 2px 0 0; font-size: 14px; color: var(--hs); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .title a { color: inherit; }
  .title code { font-size: 12.5px; }
  /* On narrow windows the lantern row is clipped rather than the title or the buttons. */
  .lanterns { display: flex; align-items: flex-start; height: 50px; flex: 0 1 auto; min-width: 0; overflow: hidden; }
  .lantern { flex: none; }
  .lantern { padding: 0; border: 0; background: none; width: 40px; height: 50px; }
  .bar { width: 200px; height: 10px; border-radius: 5px; background: var(--paper); overflow: hidden; }
  .bar div { height: 100%; background: #ffc44d; }
  .progress { font-weight: 700; white-space: nowrap; color: var(--ht); margin: 0 8px; }
  .pill {
    background: var(--paper); border: 0; border-radius: 999px; padding: 10px 20px; font-weight: 700;
    color: var(--ink); white-space: nowrap;
  }
  .pill[aria-pressed='true'] { outline: 2px solid var(--action); }

  .layout { display: grid; grid-template-columns: 240px 1fr; gap: 24px; padding: 20px 28px 40px 12px; }
  aside h2 { font-size: 15px; margin: 18px 0 6px 12px; }
  aside h2:first-child { margin-top: 4px; }
  .item {
    display: grid; grid-template-columns: 1fr auto; width: 100%; min-height: 48px; text-align: left;
    background: transparent; border: 0; border-radius: 10px; padding: 6px 12px; color: var(--ink);
  }
  .item:hover { background: var(--hover); }
  .item.on { background: var(--paper); }
  .item small { grid-column: 1; color: var(--sub); font-size: 13px; }
  .item .tick { grid-row: 1 / 3; grid-column: 2; align-self: center; color: var(--tick); font-weight: 700; }
  .skipped { margin: 4px 12px; }
  .skipped small { color: var(--sub); }

  main { min-width: 0; }
  .top { display: flex; justify-content: space-between; align-items: flex-start; gap: 16px; }
  .headline { font-size: 22px; margin: 0; }
  .sub { margin: 2px 0 16px; }
  .mark, .outline {
    border: 1.5px solid var(--action); color: var(--action); background: none;
    border-radius: 999px; padding: 10px 22px; font-weight: 700; white-space: nowrap;
  }
  .outline { border-color: var(--ink); color: var(--ink); }
  .panes { display: grid; grid-template-columns: 1fr 1fr; gap: 24px; align-items: start; }
  .panes.single { grid-template-columns: 1fr; }
  .panes.with-crossing { grid-template-columns: 1fr 104px 1fr; gap: 12px; }
  .crossing { align-self: center; width: 104px; height: 98px; border-radius: 14px; overflow: hidden; }
  .crossing :global(svg) { width: 104px; height: 98px; display: block; }
  .side { display: flex; flex-direction: column; gap: 16px; min-width: 0; }
  .facts { margin-top: 24px; max-width: 760px; }
  .facts h3 { font-size: 16px; margin: 0 0 6px; }
  .fact { display: grid; grid-template-columns: 120px 1fr; gap: 12px; padding: 10px 0; border-top: 1px solid var(--hair); }
  .keys { color: var(--sub); font-size: 13px; margin-top: 24px; }
  .message { padding: 28px; }
  .checkout { margin-top: 8px; }
  .notice {
    position: fixed; left: 50%; bottom: 24px; transform: translateX(-50%); z-index: 20;
    display: flex; gap: 12px; align-items: center; max-width: 640px;
    background: var(--ink); color: var(--paper); border-radius: 12px; padding: 12px 16px;
  }
  .notice button { border: 0; background: none; color: inherit; }

  .closing { background: var(--paper); border-radius: 14px; overflow: hidden; max-width: 720px; }
  .scene :global(svg) { display: block; width: 100%; height: auto; aspect-ratio: 1100 / 380; }
  .closing-text { display: flex; justify-content: space-between; align-items: center; gap: 16px; padding: 24px 32px; }
  .closing-text h2 { margin: 0; font-size: 24px; }
  .closing-text p { margin: 2px 0 0; }
</style>
