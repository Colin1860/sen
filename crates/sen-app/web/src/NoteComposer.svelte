<script lang="ts">
  type Props = {
    /** Where the note goes, as words. */
    where: string;
    /** Saves; resolves to whether it worked. */
    onsave: (text: string) => Promise<boolean>;
    oncancel: () => void;
  };
  let { where, onsave, oncancel }: Props = $props();

  let text = $state('');
  let saving = $state(false);

  async function save() {
    if (!text.trim() || saving) return;
    saving = true;
    if (await onsave(text)) text = '';
    saving = false;
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) save();
    if (e.key === 'Escape') oncancel();
  }
</script>

<div class="composer">
  <p class="where">New note · {where}</p>
  <!-- svelte-ignore a11y_autofocus -->
  <textarea bind:value={text} onkeydown={onKey} rows="3" autofocus aria-label="New note" placeholder="What do you want to remember or ask?"></textarea>
  <div class="row">
    <button class="btn-action small" disabled={saving || !text.trim()} onclick={save}>Save note</button>
    <button class="btn-link" onclick={oncancel}>Cancel</button>
    <span class="hint">⌘ Enter to save · Esc to cancel</span>
  </div>
</div>

<style>
  .composer { background: var(--paper); border-radius: 12px; padding: 12px 16px; }
  .where { margin: 0 0 6px; font-size: 13px; color: var(--sub); }
  textarea {
    width: 100%; font: inherit; padding: 8px; border-radius: 8px;
    border: 1px solid var(--hair); background: var(--ground); color: var(--ink); resize: vertical;
  }
  .row { display: flex; gap: 10px; align-items: center; margin-top: 8px; flex-wrap: wrap; }
  .hint { font-size: 13px; color: var(--sub); }
</style>
