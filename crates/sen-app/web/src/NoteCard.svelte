<script lang="ts">
  import { deleteNote, updateNote, type Note } from './api';
  import { fileName, KIND_WORD } from './words';

  type Props = {
    note: Note;
    /** Say where the note is (in a list of all notes); not needed next to its code. */
    showWhere?: boolean;
    /** Something changed: load the notes again. Gets an error message, if any. */
    onchanged: (error: string | null) => void;
    /** Go to the note's code. */
    onjump?: () => void;
  };
  let { note, showWhere = false, onchanged, onjump }: Props = $props();

  let editing = $state(false);
  let text = $state('');
  let busy = $state(false);

  async function run(f: () => Promise<string | null>) {
    busy = true;
    const err = await f();
    busy = false;
    onchanged(err);
  }

  function startEdit() {
    text = note.body;
    editing = true;
  }

  async function save() {
    if (!text.trim()) return;
    await run(() => updateNote(note.id, { body: text }));
    editing = false;
  }

  function remove() {
    if (confirm('Delete this note? This cannot be undone.')) run(() => deleteNote(note.id));
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) save();
    if (e.key === 'Escape') editing = false;
  }

  const a = $derived(note.anchor);
  const p = $derived(note.place);
  const lines = (s: number, e: number) => (s === e ? `line ${s}` : `lines ${s}–${e}`);
  const item = $derived(a?.item ? `${a.kind ? (KIND_WORD[a.kind] ?? a.kind) + ' ' : ''}${a.item}` : null);
  const where = $derived.by(() => {
    if (!a) return 'On the whole review';
    const side = a.side === 'before' ? 'Before' : 'After';
    if (p && p.status !== 'lost') return `${side}, ${fileName(p.path)} ${lines(p.start, p.end)}${item ? ` · ${item}` : ''}`;
    return `${side}, ${fileName(a.path)} ${lines(a.start, a.end)}${item ? ` · ${item}` : ''}`;
  });
  const status = $derived.by(() => {
    if (!p) return null;
    switch (p.status) {
      case 'here':
        return null;
      case 'moved':
        return { word: 'Moved', text: `The code is now in ${p.path} at ${lines(p.start, p.end)}.` };
      case 'changed':
        return { word: 'Code changed', text: `The lines you wrote this on changed. Shown on the whole ${item ?? 'item'}.` };
      case 'lost':
        return { word: 'Not found', text: 'sen could not find this code in the version on screen. It was:' };
    }
  });
</script>

<article class={['note', { done: note.state === 'done' }]}>
  {#if showWhere || status}
    <header>
      {#if showWhere}<span class="where">{where}</span>{/if}
      {#if status}<span class={['status', p?.status]}>{status.word}</span>{/if}
    </header>
  {/if}
  {#if status}<p class="why">{status.text}</p>{/if}
  {#if p?.status === 'lost' && a}<pre class="was">{a.text}</pre>{/if}

  {#if editing}
    <!-- svelte-ignore a11y_autofocus -->
    <textarea bind:value={text} onkeydown={onKey} rows="3" autofocus aria-label="Note"></textarea>
    <div class="actions">
      <button class="primary" disabled={busy || !text.trim()} onclick={save}>Save</button>
      <button class="plain" onclick={() => (editing = false)}>Cancel</button>
    </div>
  {:else}
    <p class="body">{note.body}</p>
    <div class="actions">
      {#if onjump && p?.status !== 'lost'}<button class="plain" onclick={onjump}>Show code</button>{/if}
      <button class="plain" disabled={busy} onclick={() => run(() => updateNote(note.id, { state: note.state === 'done' ? 'open' : 'done' }))}>
        {note.state === 'done' ? 'Reopen' : 'Done'}
      </button>
      <button class="plain" onclick={startEdit}>Edit</button>
      <button class="plain" disabled={busy} onclick={remove}>Delete</button>
    </div>
  {/if}
</article>

<style>
  .note { background: var(--paper); border-radius: 12px; padding: 12px 16px; border-left: 4px solid var(--action); }
  .note.done { border-left-color: var(--hair); opacity: 0.75; }
  .note.done .body { text-decoration: line-through; }
  header { display: flex; justify-content: space-between; gap: 12px; font-size: 13px; color: var(--sub); }
  .status { font-weight: 700; color: var(--ink); }
  .status.lost, .status.changed { color: var(--action); }
  .why { margin: 4px 0 0; font-size: 13px; color: var(--sub); }
  .was { margin: 6px 0 0; padding: 8px; background: var(--hover); border-radius: 8px; font-size: 12.5px; overflow-x: auto; }
  .body { margin: 6px 0 0; white-space: pre-wrap; overflow-wrap: anywhere; }
  textarea {
    width: 100%; box-sizing: border-box; margin-top: 6px; font: inherit; padding: 8px; border-radius: 8px;
    border: 1px solid var(--hair); background: var(--ground); color: var(--ink); resize: vertical;
  }
  .actions { display: flex; gap: 4px; margin-top: 6px; }
  .plain {
    border: 0; background: none; color: var(--action); font-size: 13px; text-decoration: underline;
    padding: 4px 6px; border-radius: 6px;
  }
  .primary {
    border: 0; background: var(--action); color: var(--paper); font-weight: 700; border-radius: 999px; padding: 6px 16px;
  }
  .primary:disabled { opacity: 0.6; }
</style>
