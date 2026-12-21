<script lang="ts">
  import { changeEffects, churn, type Change, type ChangeEffects, type Checkout, type Churn, type NoteLines, type Report, type Rev } from './api';
  import ImpactSection from './ImpactSection.svelte';
  import EffectsSection from './EffectsSection.svelte';
  import { place } from './effectNotes';
  import { fx } from './effects.svelte';
  import CheckoutNote from './CheckoutNote.svelte';
  import NoteCard from './NoteCard.svelte';
  import NoteComposer from './NoteComposer.svelte';
  import RegionPane from './RegionPane.svelte';
  import { ScrollPair, scrollSync } from './scrollSync.svelte';
  import { notedLines } from './notes';
  import { notes } from './notes.svelte';
  import { crosses, sameCode } from './review';
  import type { Theme } from './themes';
  import { churnFact, facts, fileName, headline, isTest, lifecycle, lineRange, tagOf, testWhy } from './words';

  type Props = {
    report: Report;
    change: Change;
    /** Its index in the report. */
    index: number;
    read: boolean;
    wholeFile: boolean;
    checkout: Checkout | null;
    theme: Theme;
    ontoggleread: () => void;
    onbrowse: (rev: Rev, path: string, line: number) => void;
    onedit: (path: string, line: number) => void;
    ondefinition: (rev: Rev, path: string, line: number, name: string) => void;
  };
  let p: Props = $props();

  const heading = $derived(headline(p.change));
  const tag = $derived(tagOf(p.change));
  /** Lines edited inside a move, per side. */
  const edited = $derived.by(() => {
    const h = p.change.hints.find((h) => h.kind === 'EditedInMove');
    return h?.kind === 'EditedInMove' ? { base: h.before, head: h.after } : { base: [], head: [] };
  });
  const sides = $derived([
    { rev: 'base' as const, regions: p.change.before, word: 'Before', tone: sameCode(p.change) ? 'moved' : 'removed' },
    { rev: 'head' as const, regions: p.change.after, word: 'After', tone: sameCode(p.change) ? 'moved' : 'added' },
  ] as const);
  const crossing = $derived(crosses(p.change));

  // The n-th pane before scrolls with the n-th pane after.
  const both = $derived(p.change.before.length > 0 && p.change.after.length > 0);
  const pairs: ScrollPair[] = [];
  const pairAt = (i: number) => (pairs[i] ??= new ScrollPair());
  function toggleSync(on: boolean) {
    scrollSync.on = on;
    if (on) for (const pr of pairs) pr.realign();
  }
  const mine = $derived(notes.of(p.index));
  const draftAt = $derived(notes.draft?.at ?? null);
  const id = $derived(p.report.change_ids[p.index]);
  // How often the item changed before: a fact, cheap enough to ask for every change.
  let history = $state<Churn | null>(null);
  $effect(() => {
    const asked = id;
    history = null;
    churn(asked)
      .then((c) => {
        if (asked === id) history = c;
      })
      .catch(() => {});
  });
  const historyFact = $derived(history ? churnFact(history) : null);
  // Effects, once both versions are built: written on the code and listed below it.
  let effects = $state<ChangeEffects | null>(null);
  const built = $derived(fx.status?.state === 'done');
  $effect(() => {
    const asked = id;
    effects = null;
    if (!built) return;
    changeEffects(asked)
      .then((e) => {
        if (asked === id) effects = e;
      })
      .catch(() => {});
  });
  const where = (at: NoteLines) =>
    `${at.side === 'base' ? 'Before' : 'After'}, ${fileName(at.path)} ${lineRange(at.start, at.end)}`;
</script>

<main>
  <div class="top">
    <div>
      <h2 class="headline">
        {heading[0]}
        {#if tag}<span class={['tag', 'big', tag.cls]}>{tag.word}</span>{/if}
        {#if testWhy(p.change) && !(lifecycle(p.change) && isTest(p.change))}<span class="tag big test" title={`Test code: ${testWhy(p.change)}`}>Test</span>{/if}
      </h2>
      <p class="sub">{heading[1]}</p>
    </div>
    <div class="top-actions">
      {#if both}
        <label class="sync" title="Scroll before and after together">
          <input type="checkbox" checked={scrollSync.on} onchange={(e) => toggleSync(e.currentTarget.checked)} />
          Scroll together
        </label>
      {/if}
      <button class="btn-action" onclick={p.ontoggleread}>{p.read ? 'Mark as unread' : 'Mark as read'}</button>
    </div>
  </div>

  <div class={['panes', { single: !p.change.before.length || !p.change.after.length, 'with-crossing': crossing }]}>
    {#each sides as s, k (s.rev)}
      {#if k === 1 && crossing}
        {#key p.index}
          <div class="crossing" role="img" aria-label={p.theme.crossingLabel}>{@html p.theme.art.crossing}</div>
        {/key}
      {/if}
      {#if s.regions.length}
        <div class="side">
          {#each s.regions as r, i}
            <RegionPane
              pair={both ? pairAt(i) : undefined}
              region={r}
              rev={s.rev}
              caption={`${s.word}, ${fileName(r.path)}`}
              tone={s.tone}
              edits={edited[s.rev]}
              wholeFile={p.wholeFile}
              onopen={() => p.onbrowse(s.rev, r.path, r.item.start)}
              onedit={s.rev === 'head' ? () => p.onedit(r.path, (r.changed[0] ?? r.item).start) : undefined}
              noted={notedLines(notes.list, r, s.rev, p.wholeFile)}
              onnote={(l) => notes.start({ side: s.rev, path: r.path, ...l })}
              ondefinition={(line, name) => p.ondefinition(s.rev, r.path, line, name)}
              placed={place(effects, s.rev, r.item.end)}
            />
          {/each}
        </div>
      {/if}
    {/each}
  </div>

  {#if p.change.after.length}
    <div class="checkout"><CheckoutNote checkout={p.checkout} path={p.change.after[0].path} reviewHead={p.report.head} /></div>
  {/if}

  {#if draftAt || mine.length}
    <section class="your-notes">
      <h3>Your notes</h3>
      {#if draftAt}
        <NoteComposer where={where(draftAt)} onsave={(t) => notes.save(t)} oncancel={() => (notes.draft = null)} />
      {/if}
      {#each mine as n (n.id)}
        <NoteCard note={n} showWhere onchanged={notes.changed} />
      {/each}
    </section>
  {/if}

  <section class="facts">
    <h3>What to know</h3>
    {#each facts(p.change) as f}
      <div class="fact"><b>{f.head}</b><span>{f.text}</span></div>
    {/each}
    {#if historyFact}
      <div class="fact"><b>{historyFact.head}</b><span>{historyFact.text}</span></div>
    {/if}
  </section>

  {#if p.change.label}
    <ImpactSection {id} onbrowse={p.onbrowse} />
  {/if}
  {#if [...p.change.before, ...p.change.after].some((r) => r.path.endsWith('.rs'))}
    <EffectsSection
      data={effects}
      paths={[p.change.before[0]?.path ?? null, p.change.after[0]?.path ?? null]}
      onbrowse={p.onbrowse}
    />
  {/if}
  <p class="keys">
    j / k next and previous · f item or whole file ({p.wholeFile ? 'whole file' : 'item'}) · m mark as read · n note · b browse files · F12 or ⌘-click a name: its definition
  </p>
</main>

<style>
  main { min-width: 0; }
  .top-actions { display: flex; align-items: center; gap: 16px; flex-shrink: 0; }
  .sync { display: flex; align-items: center; gap: 6px; font-size: 14px; color: var(--sub); cursor: pointer; user-select: none; }
  .sync input { accent-color: var(--action); margin: 0; }
  .top { display: flex; justify-content: space-between; align-items: flex-start; gap: 16px; }
  .headline { font-size: 22px; margin: 0; }
  .sub { margin: 2px 0 16px; }
  .panes { display: grid; grid-template-columns: 1fr 1fr; gap: 24px; align-items: start; }
  .panes.single { grid-template-columns: 1fr; }
  .panes.with-crossing { grid-template-columns: 1fr 104px 1fr; gap: 12px; }
  .crossing { align-self: center; width: 104px; height: 98px; border-radius: 14px; overflow: hidden; }
  .crossing :global(svg) { width: 104px; height: 98px; display: block; }
  .side { display: flex; flex-direction: column; gap: 16px; min-width: 0; }
  .checkout { margin-top: 8px; }
  .your-notes { margin-top: 24px; max-width: 760px; display: flex; flex-direction: column; gap: 10px; }
  .your-notes h3 { font-size: 16px; margin: 0; }
  .facts { margin-top: 24px; max-width: 760px; }
  .facts h3 { font-size: 16px; margin: 0 0 6px; }
  .fact { display: grid; grid-template-columns: 120px 1fr; gap: 12px; padding: 10px 0; border-top: 1px solid var(--hair); }
  .keys { color: var(--sub); font-size: 13px; margin-top: 24px; }
</style>
