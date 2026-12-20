<script lang="ts">
  import { followTheDayThumb, themes, type ThemeChoice } from './themes';

  type Props = { choice: ThemeChoice; onchoose: (c: ThemeChoice) => void };
  let { choice, onchoose }: Props = $props();
  let open = $state(false);

  const options = $derived([
    { id: 'day', title: 'Follow the day', note: 'Meadow from 5:00, train from 12:00, bathhouse from 18:00', thumb: followTheDayThumb },
    ...themes.map((t) => ({ id: t.id, title: t.title, note: '', thumb: t.art.thumb })),
  ]);

  function choose(id: string) {
    onchoose(id);
    open = false;
  }
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && (open = false)} />

<div class="picker">
  <button class="pill" aria-haspopup="menu" aria-expanded={open} onclick={() => (open = !open)}>Theme</button>
  {#if open}
    <div class="menu" role="menu">
      {#each options as o (o.id)}
        <button class="opt" role="menuitemradio" aria-checked={choice === o.id} onclick={() => choose(o.id)}>
          <span class="thumb">{@html o.thumb}</span>
          <span class="text">
            {o.title}
            {#if o.note}<small>{o.note}</small>{/if}
          </span>
          {#if choice === o.id}<span class="check" aria-hidden="true">✓</span>{/if}
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .picker { position: relative; }
  .pill { background: var(--paper); border: 0; border-radius: 999px; padding: 10px 20px; font-weight: 700; color: var(--ink); }
  .menu {
    position: absolute; right: 0; top: calc(100% + 8px); z-index: 10; width: 320px;
    background: var(--paper); border: 1px solid var(--hair); border-radius: 14px; padding: 6px;
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.15);
  }
  .opt {
    display: flex; width: 100%; min-height: 52px; align-items: center; gap: 12px; padding: 6px 10px;
    border: 0; border-radius: 10px; background: transparent; text-align: left; color: var(--ink);
  }
  .opt:hover { background: var(--hover); }
  .thumb { flex: none; width: 52px; height: 34px; border-radius: 6px; overflow: hidden; }
  .thumb :global(svg) { width: 52px; height: 34px; display: block; }
  .text { flex: 1; display: flex; flex-direction: column; }
  .text small { color: var(--sub); font-size: 12px; }
  .check { color: var(--tick); font-weight: 700; }
</style>
