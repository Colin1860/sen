<script lang="ts">
  import { notice } from './notice.svelte';
</script>

{#if notice.text}
  <div class="notice" role="alert">
    <span>{notice.text}</span>
    <button onclick={() => (notice.text = null)} aria-label="Dismiss">✕</button>
  </div>
{/if}

<style>
  .notice {
    position: fixed; left: 50%; bottom: 24px; transform: translateX(-50%); z-index: 20;
    display: flex; gap: 12px; align-items: center; max-width: 640px;
    background: var(--ink); color: var(--paper); border-radius: 12px; padding: 12px 16px;
  }
  .notice button { border: 0; background: none; color: inherit; }
</style>
