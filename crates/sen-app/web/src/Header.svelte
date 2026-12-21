<script lang="ts">
  import type { Change, Report } from './api';
  import ThemePicker from './ThemePicker.svelte';
  import { notes } from './notes.svelte';
  import type { Theme, ThemeChoice } from './themes';
  import type { View } from './nav';

  type Props = {
    report: Report | null;
    view: View;
    selected: number;
    read: Set<number>;
    /** Whether read marks are kept across runs. */
    saved: boolean;
    theme: Theme;
    choice: ThemeChoice;
    onnavigate: (v: View) => void;
    onchoose: (c: ThemeChoice) => void;
  };
  let p: Props = $props();

  const home = $derived(p.view.kind === 'home' || !p.report);
  const total = $derived(p.report?.changes.length ?? 0);
  const back = $derived<View>({ kind: 'review', change: p.selected });
</script>

{#snippet shas(base: string, head: string, commits: number | null)}
  <code title={base}>{base.slice(0, 10)}</code> → <code title={head}>{head.slice(0, 10)}</code>{#if commits !== null}, {commits}
    commit{commits === 1 ? '' : 's'}{/if}
{/snippet}

<header class="sky">
  <div class="art" aria-hidden="true">{@html p.theme.art.header}</div>
  <div class="title">
    {#if home || !p.report}
      <h1>Chihiro</h1>
      <p>Your reviews</p>
    {:else if p.report.mr}
      <h1>{p.report.title}</h1>
      <p>
        {p.report.repo} · <code>{p.report.mr.source_branch}</code> into <code>{p.report.mr.target_branch}</code> · by
        {p.report.mr.author} · {@render shas(p.report.base, p.report.head, p.report.commits)} ·
        <a href={p.report.mr.web_url} target="_blank" rel="noreferrer noopener">GitLab</a>
      </p>
    {:else}
      <h1>
        {p.report.repo}{#if p.report.branch}<span class="sep">·</span><code>{p.report.branch}</code>{/if}<span class="sep">·</span>{p.report.title}
      </h1>
      <p>{@render shas(p.report.base, p.report.head, p.report.commits)}</p>
    {/if}
  </div>
  {#if !home && total > 0}
    <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax={total} aria-valuenow={p.read.size}>
      <div style:width={`${(p.read.size / total) * 100}%`}></div>
    </div>
    <p class="progress" title={p.saved ? 'Kept for next time' : 'Not saved: sen could not open its store'}>
      {p.read.size} of {total} read{p.saved ? '' : ' (not saved)'}
    </p>
  {/if}
  {#if p.report && p.view.kind === 'review'}
    <button class="btn-pill" onclick={() => p.onnavigate({ kind: 'browse', rev: 'head', path: null, line: null })}>Browse files</button>
  {:else if p.report && p.view.kind === 'browse'}
    <button class="btn-pill" onclick={() => p.onnavigate(back)}>Back to review</button>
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
  h1 code { font-size: 16px; font-weight: 700; }
  .sep { margin: 0 8px; opacity: 0.6; font-weight: 400; }
  .bar { flex: none; width: 200px; height: 10px; border-radius: 5px; background: var(--paper); overflow: hidden; }
  .bar div { height: 100%; background: #ffc44d; }
  .progress { font-weight: 700; white-space: nowrap; color: var(--ht); margin: 0 8px; }
</style>
