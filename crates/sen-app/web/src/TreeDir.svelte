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
    /** Changes per file, shown next to it. */
    counts?: Map<string, number>;
    /** Folders that hold changed files, marked so they show while folded. */
    marked?: Set<string>;
    /** Changed files whose changes are all test code. */
    tests?: Set<string>;
  };
  let { node, open, current, changed, ontoggle, onopen, counts, marked, tests }: Props = $props();
  const base = (p: string) => p.slice(p.lastIndexOf('/') + 1);
</script>

<ul>
  {#each node.dirs as d (d.path)}
    <li>
      <button class="dir" aria-expanded={open.has(d.path)} onclick={() => ontoggle(d.path)}>
        <span class="chev" aria-hidden="true">{open.has(d.path) ? '▾' : '▸'}</span><span class="name">{d.name}</span>
        {#if marked?.has(d.path)}<span class="ring" aria-label="holds changes"></span>{/if}
      </button>
      {#if open.has(d.path)}
        <Self node={d} {open} {current} {changed} {ontoggle} {onopen} {counts} {marked} {tests} />
      {/if}
    </li>
  {/each}
  {#each node.files as f (f)}
    <li>
      <button class={['file', { on: f === current }]} aria-current={f === current} onclick={() => onopen(f)}>
        <span class="name">{base(f)}</span>{#if changed.has(f)}<span class="dot" aria-label="changed in this review"></span>{/if}
        {#if tests?.has(f)}<span class="tag test">Test</span>{/if}
        {#if counts?.get(f)}<span class="count">{counts.get(f)}</span>{/if}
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
  .ring { width: 5px; height: 5px; border-radius: 50%; border: 1.5px solid var(--action); flex: none; }
  .name { overflow: hidden; text-overflow: ellipsis; }
  .tag.test { font-family: var(--font-ui); font-size: 10px; line-height: 15px; padding: 0 6px; margin: 0; flex: none; }
  .count { margin-left: auto; font-family: var(--font-ui); font-size: 11px; color: var(--sub); }
</style>
