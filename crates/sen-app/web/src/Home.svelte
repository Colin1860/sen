<script lang="ts">
  import { archiveReview, deleteReview, fresh, reviews as loadReviews, type ReviewItem, type ReviewList } from './api';

  type Props = {
    /** Opens a review; resolves to an error message, or null once it is open. */
    onopen: (id: number) => Promise<string | null>;
    /** The review open now was deleted, so none is open any more. */
    onclosed: () => void;
  };
  let { onopen, onclosed }: Props = $props();

  let list = $state<ReviewList | null>(null);
  let error = $state<string | null>(null);
  let showArchived = $state(false);
  // Per review: what "check for new commits" found, and which one is being opened.
  let freshness = $state<Record<number, string>>({});
  let opening = $state<number | null>(null);
  let openError = $state<Record<number, string>>({});

  const refresh = () =>
    loadReviews()
      .then((l) => (list = l))
      .catch((e) => (error = String(e)));
  refresh();

  const active = $derived(list?.reviews.filter((r) => !r.archived) ?? []);
  const archived = $derived(list?.reviews.filter((r) => r.archived) ?? []);

  async function open(r: ReviewItem) {
    opening = r.id;
    openError = { ...openError, [r.id]: '' };
    const err = await onopen(r.id);
    opening = null;
    if (err) openError = { ...openError, [r.id]: err };
  }

  async function check(r: ReviewItem) {
    freshness = { ...freshness, [r.id]: r.kind === 'mr' ? 'Asking GitLab…' : 'Looking…' };
    const f = await fresh(r.id);
    const text =
      typeof f === 'string'
        ? `Could not check: ${f}`
        : f.changed
          ? `New commits: now at ${f.head.slice(0, 8)}. Open to see what changed.`
          : 'No new commits.';
    freshness = { ...freshness, [r.id]: text };
  }

  // Deleting asks once more, on the card itself.
  let confirming = $state<number | null>(null);
  async function remove(r: ReviewItem) {
    confirming = null;
    const err = await deleteReview(r.id);
    if (err) error = err;
    else {
      if (list?.current === r.id) onclosed();
      refresh();
    }
  }

  async function archive(r: ReviewItem, value: boolean) {
    const err = await archiveReview(r.id, value);
    if (err) error = err;
    else refresh();
  }

  /** "today 14:02", "yesterday", "3 days ago", or a date. */
  function when(secs: number): string {
    const d = new Date(secs * 1000);
    const days = Math.floor((startOfDay(new Date()) - startOfDay(d)) / 86_400_000);
    const time = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    if (days <= 0) return `today ${time}`;
    if (days === 1) return `yesterday ${time}`;
    if (days < 7) return `${days} days ago`;
    return d.toLocaleDateString();
  }
  const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();

  /** The repository folder's name, enough to tell reviews apart. */
  const repoName = (p: string) => p.split('/').filter(Boolean).pop() ?? p;
</script>

{#snippet card(r: ReviewItem)}
  <li class={['card', { current: list?.current === r.id }]}>
    <div class="main">
      <div class="title">
        <span class={['kind', r.kind]}>{r.kind === 'mr' ? 'MR' : 'range'}</span>
        <h3>{r.title}</h3>
        {#if list?.current === r.id}<span class="now">open now</span>{/if}
      </div>
      <p class="meta">
        <span title={r.repo}>{repoName(r.repo)}</span> · last opened {when(r.last_opened)} · at <code>{r.head.slice(0, 8)}</code>
        {#if r.url}· <a href={r.url} target="_blank" rel="noreferrer noopener">GitLab</a>{/if}
      </p>
      <div class="progress" role="progressbar" aria-valuemin="0" aria-valuemax={r.total} aria-valuenow={r.read}>
        <div class="bar"><div style:width={`${r.total ? (r.read / r.total) * 100 : 100}%`}></div></div>
        <span>{r.read} of {r.total} read{r.open_notes ? ` · ${r.open_notes} open ${r.open_notes === 1 ? 'note' : 'notes'}` : ''}</span>
      </div>
      {#if freshness[r.id]}<p class="note">{freshness[r.id]}</p>{/if}
      {#if openError[r.id]}<p class="note error">{openError[r.id]}</p>{/if}
    </div>
    <div class="actions">
      <button class="btn-primary" disabled={opening !== null} onclick={() => open(r)}>
        {opening === r.id ? 'Opening…' : list?.current === r.id ? 'Back to it' : 'Open'}
      </button>
      <button class="btn-link" onclick={() => check(r)}>Check for new commits</button>
      <button class="btn-link" onclick={() => archive(r, !r.archived)}>{r.archived ? 'Unarchive' : 'Archive'}</button>
      {#if r.archived}
        {#if confirming === r.id}
          <p class="confirm">
            Delete for good, with its read marks{r.open_notes ? ` and ${r.open_notes} open ${r.open_notes === 1 ? 'note' : 'notes'}` : ' and notes'}?{list?.current === r.id ? ' It is open now; this closes it.' : ''}
          </p>
          <button class="btn-action small" onclick={() => remove(r)}>Delete</button>
          <button class="btn-link" onclick={() => (confirming = null)}>Keep it</button>
        {:else}
          <button class="btn-link" onclick={() => (confirming = r.id)}>Delete…</button>
        {/if}
      {/if}
    </div>
  </li>
{/snippet}

<main class="home">
  <h2>Your reviews</h2>
  {#if error}
    <p class="note error">{error}</p>
  {:else if !list}
    <p class="note">Loading…</p>
  {:else if !list.saved}
    <p class="note">sen could not open its store this run, so there is no history to show.</p>
  {:else if list.reviews.length === 0}
    <p class="empty">
      No reviews yet. Start one from a terminal with <code>sen &lt;merge request URL&gt;</code> in a clone of the
      project, or <code>sen --range main...my-branch</code>.
    </p>
  {:else}
    <ul>
      {#each active as r (r.id)}{@render card(r)}{/each}
    </ul>
    {#if archived.length}
      <button class="btn-link toggle" aria-expanded={showArchived} onclick={() => (showArchived = !showArchived)}>
        {showArchived ? 'Hide' : 'Show'} archived ({archived.length})
      </button>
      {#if showArchived}
        <ul class="archived">
          {#each archived as r (r.id)}{@render card(r)}{/each}
        </ul>
      {/if}
    {/if}
  {/if}
  <p class="foot">Kept only on this computer. Opening a review shows its latest version; read marks stay on changes that did not change.</p>
</main>

<style>
  .home { max-width: 900px; margin: 0 auto; padding: 24px 28px 48px; }
  h2 { font-size: 22px; margin: 0 0 16px; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 12px; }
  .card {
    display: flex; gap: 16px; justify-content: space-between; align-items: flex-start;
    background: var(--paper); border: 1px solid var(--hair2); border-radius: 14px; padding: 16px 18px;
  }
  .card.current { border-color: var(--action); }
  .main { flex: 1; min-width: 0; }
  .title { display: flex; align-items: center; gap: 10px; }
  .title h3 { margin: 0; font-size: 17px; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .kind { flex: none; font-size: 12px; font-weight: 700; border-radius: 6px; padding: 1px 7px; border: 1px solid var(--border); color: var(--sub); }
  .now { flex: none; font-size: 12px; color: var(--action); font-weight: 700; }
  .meta { margin: 4px 0 10px; font-size: 13px; color: var(--sub); }
  .meta a { color: inherit; }
  .meta code { font-size: 12px; }
  .progress { display: flex; align-items: center; gap: 10px; font-size: 13px; }
  .bar { width: 200px; height: 8px; border-radius: 4px; background: var(--hair2); overflow: hidden; }
  .bar div { height: 100%; background: var(--tick); }
  .actions { display: flex; flex-direction: column; gap: 6px; align-items: stretch; flex: none; }
  .toggle { margin: 16px 0 8px; }
  .archived { opacity: 0.8; }
  .confirm { margin: 6px 0 2px; font-size: 13px; color: var(--ink); max-width: 220px; }
  .note { margin: 8px 0 0; font-size: 13px; color: var(--sub); }
  .note.error { color: var(--action); white-space: pre-wrap; }
  .empty { background: var(--paper); border-radius: 14px; padding: 20px; }
  .foot { margin-top: 28px; font-size: 13px; color: var(--sub); }
</style>
