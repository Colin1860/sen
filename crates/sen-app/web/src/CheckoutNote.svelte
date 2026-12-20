<script lang="ts">
  import type { Checkout } from './api';

  // Says why line numbers in the editor may not match what is on screen.
  type Props = { checkout: Checkout | null; path?: string | null; reviewHead: string };
  let { checkout, path = null, reviewHead }: Props = $props();
  const dirty = $derived(!!(checkout && path && checkout.uncommitted.includes(path)));
</script>

{#if checkout && !checkout.at_review_head}
  <p class="note">
    Your checkout is at <code>{checkout.head?.slice(0, 8) ?? 'no commit'}</code>, not the reviewed
    <code>{reviewHead.slice(0, 8)}</code>. VS Code may show other lines.
  </p>
{:else if dirty}
  <p class="note">This file has uncommitted changes in your checkout. VS Code may show other lines.</p>
{/if}

<style>
  .note { margin: 0; font-size: 13px; color: var(--sub); }
  code { font-size: 12px; }
</style>
