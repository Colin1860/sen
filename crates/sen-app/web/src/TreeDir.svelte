<script lang="ts">
  import Self from './TreeDir.svelte';
  import type { TreeNode } from './nav';

  type Props = {
    node: TreeNode;
    open: Set<string>;
    current: string | null;
    changed: Set<string>;
    ontoggle: (dir: string) => void;
    onopen: (path: string) => void;
  };
  let { node, open, current, changed, ontoggle, onopen }: Props = $props();
  const base = (p: string) => p.slice(p.lastIndexOf('/') + 1);
</script>

<ul>
  {#each node.dirs as d (d.path)}
    <li>
      <button class="dir" aria-expanded={open.has(d.path)} onclick={() => ontoggle(d.path)}>
        <span class="chev" aria-hidden="true">{open.has(d.path) ? '▾' : '▸'}</span>{d.name}
      </button>
      {#if open.has(d.path)}
        <Self node={d} {open} {current} {changed} {ontoggle} {onopen} />
      {/if}
    </li>
  {/each}
  {#each node.files as f (f)}
    <li>
      <button class={['file', { on: f === current }]} aria-current={f === current} onclick={() => onopen(f)}>
        {base(f)}{#if changed.has(f)}<span class="dot" aria-label="changed in this review"></span>{/if}
      </button>
    </li>
  {/each}
</ul>

<style>
  ul { list-style: none; margin: 0; padding: 0 0 0 12px; }
  button {
    display: flex; align-items: center; gap: 6px; width: 100%; border: 0; background: none;
    text-align: left; padding: 3px 8px; border-radius: 6px; font-family: var(--font-code); font-size: 13px;
    color: var(--ink); white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
  }
  button:hover { background: var(--hover); }
  .file.on { background: var(--paper); font-weight: 700; }
  .chev { width: 10px; color: var(--sub); }
  .file { padding-left: 24px; }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--action); flex: none; }
</style>
