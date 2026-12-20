<script lang="ts">
  import type { Change, Report } from './api';
  import Lantern from './Lantern.svelte';
  import ThemePicker from './ThemePicker.svelte';
  import { notes } from './notes.svelte';
  import type { Theme, ThemeChoice } from './themes';
  import type { View } from './nav';
  import { name } from './words';

  type Props = {
    report: Report | null;
    view: View;
    /** Changes in sidebar order, with their index. */
    ordered: (readonly [Change, number])[];
    selected: number;
    finished: boolean;
    read: Set<number>;
    /** Whether read marks are kept across runs. */
    saved: boolean;
    theme: Theme;
    choice: ThemeChoice;
    quiet: boolean;
    onselect: (i: number) => void;
    onnavigate: (v: View) => void;
    onchoose: (c: ThemeChoice) => void;
    onquiet: () => void;
  };
  let p: Props = $props();

  // Lanterns stay readable up to this many changes; past it a progress bar stands in.
  const MAX_LANTERNS = 24;
  const home = $derived(p.view.kind === 'home' || !p.report);
  const total = $derived(p.report?.changes.length ?? 0);
  const current = (i: number) => p.view.kind === 'review' && i === p.selected && !p.finished;
  const back = $derived<View>({ kind: 'review', change: p.selected });
</script>

<header class="sky">
  {#if !p.quiet}<div class="art" aria-hidden="true">{@html p.theme.art.header}</div>{/if}
  <div class="title">
    <h1>{home || !p.report ? 'Chihiro' : p.report.title}</h1>
    {#if home || !p.report}
      <p>Your reviews</p>
    {:else if p.report.mr}
      <p>
        by {p.report.mr.author} · <code>{p.report.mr.source_branch}</code> into <code>{p.report.mr.target_branch}</code> ·
        <a href={p.report.mr.web_url} target="_blank" rel="noreferrer noopener">GitLab</a>
      </p>
    {:else}
      <p>{p.report.base.slice(0, 10)} to {p.report.head.slice(0, 10)}</p>
    {/if}
  </div>
  {#if !home && total > 0}
    {#if total <= MAX_LANTERNS}
      <nav class="lanterns" aria-label="Changes">
        {#each p.ordered as [c, i] (i)}
          <button
            class="lantern"
            title={name(c)}
            aria-label={`${name(c)}, ${p.read.has(i) ? 'read' : 'not read yet'}`}
            aria-current={current(i)}
            onclick={() => p.onselect(i)}
          >
            <Lantern theme={p.theme} quiet={p.quiet} lit={p.read.has(i)} current={current(i)} />
          </button>
        {/each}
      </nav>
    {:else}
      <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax={total} aria-valuenow={p.read.size}>
        <div style:width={`${(p.read.size / total) * 100}%`}></div>
      </div>
    {/if}
    <p class="progress" title={p.saved ? 'Kept for next time' : 'Not saved: sen could not open its store'}>
      {p.read.size} of {total} read{p.saved ? '' : ' (not saved)'}
    </p>
  {/if}
  {#if p.report && p.view.kind === 'review'}
    <button class="btn-pill" onclick={() => p.onnavigate({ kind: 'browse', rev: 'head', path: null, line: null })}>Browse files</button>
  {/if}
  {#if !home}
    <button class="btn-pill" aria-pressed={p.view.kind === 'notes'} onclick={() => p.onnavigate(p.view.kind === 'notes' ? back : { kind: 'notes' })}>
      Notes{notes.open ? ` (${notes.open})` : ''}
    </button>
    <button class="btn-pill" onclick={() => p.onnavigate({ kind: 'home' })}>All reviews</button>
  {:else if p.report}
    <button class="btn-pill" onclick={() => p.onnavigate(back)}>Back to review</button>
  {/if}
  <ThemePicker choice={p.choice} onchoose={p.onchoose} />
  <button class="btn-pill" aria-pressed={p.quiet} onclick={p.onquiet}>Quiet mode</button>
</header>

<style>
  .sky {
    position: relative; height: 96px; background: var(--sky);
    display: flex; align-items: center; gap: 16px; padding: 0 28px;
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
  .lantern { flex: none; padding: 0; border: 0; background: none; width: 40px; height: 50px; }
  .bar { width: 200px; height: 10px; border-radius: 5px; background: var(--paper); overflow: hidden; }
  .bar div { height: 100%; background: #ffc44d; }
  .progress { font-weight: 700; white-space: nowrap; color: var(--ht); margin: 0 8px; }
</style>
