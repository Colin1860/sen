<script module lang="ts">
  // Folded or not, for the rest of the run.
  const box = $state({ open: true });
</script>

<script lang="ts">
  import { fileList, type Change, type Report } from './api';
  import { testWhy } from './words';
  import { tree } from './nav';
  import TreeDir from './TreeDir.svelte';

  type Props = {
    report: Report;
    /** Changes in reading order, with their index in the report. */
    ordered: (readonly [Change, number])[];
    /** The change on screen, if any. */
    selected: number | null;
    onselect: (i: number) => void;
    /** Show a file that has no change, in place of the change. */
    onpeek: (path: string) => void;
    /** The file shown that way, if any. */
    peek: string | null;
  };
  let p: Props = $props();

  let files = $state<string[]>([]);
  $effect(() => {
    const head = p.report.head;
    fileList('head')
      .then((l) => {
        if (head === p.report.head) files = l;
      })
      .catch(() => (files = []));
  });

  const pathsOf = (c: Change) => [...new Set([...c.after, ...c.before].map((r) => r.path))];
  /** Changes per file, and the first one in reading order. */
  const byFile = $derived.by(() => {
    const m = new Map<string, { count: number; first: number }>();
    for (const [c, i] of p.ordered) {
      for (const f of pathsOf(c)) {
        const e = m.get(f);
        if (e) e.count++;
        else m.set(f, { count: 1, first: i });
      }
    }
    return m;
  });
  const changed = $derived(new Set(byFile.keys()));
  /** Changed files where every change is test code. */
  const tests = $derived.by(() => {
    const all = new Map<string, boolean>();
    for (const [c] of p.ordered) for (const f of pathsOf(c)) all.set(f, (all.get(f) ?? true) && testWhy(c) !== null);
    return new Set([...all].filter(([, t]) => t).map(([f]) => f));
  });
  const counts = $derived(new Map([...byFile].map(([f, e]) => [f, e.count])));
  // Files the MR deletes are not in the head list; keep them in the tree.
  const root = $derived(tree([...new Set([...files, ...changed])]));
  const folders = (path: string) => {
    const parts = path.split('/').slice(0, -1);
    return parts.map((_, k) => parts.slice(0, k + 1).join('/'));
  };
  const marked = $derived(new Set([...changed].flatMap(folders)));
  const current = $derived.by(() => {
    if (p.peek) return p.peek;
    if (p.selected === null) return null;
    const c = p.report.changes[p.selected];
    return (c?.after[0] ?? c?.before[0])?.path ?? null;
  });

  // Folders leading to changes start open; the rest stay folded.
  let open = $state<Set<string>>(new Set());
  let seeded = '';
  $effect(() => {
    if (seeded === p.report.head) return;
    seeded = p.report.head;
    open = new Set(marked);
  });
  // Follow the change on screen.
  $effect(() => {
    if (!current) return;
    const need = folders(current).filter((d) => !open.has(d));
    if (need.length) open = new Set([...open, ...need]);
  });
  function toggle(dir: string) {
    const next = new Set(open);
    if (next.has(dir)) next.delete(dir);
    else next.add(dir);
    open = next;
  }
  function choose(path: string) {
    const e = byFile.get(path);
    if (e) p.onselect(e.first);
    else p.onpeek(path);
  }
</script>

<section class="files">
  <button class="head" aria-expanded={box.open} onclick={() => (box.open = !box.open)}>
    <span class="chev" aria-hidden="true">{box.open ? '▾' : '▸'}</span>
    <h2>Files</h2>
    <span class="sub">{changed.size} changed</span>
  </button>
  {#if box.open}
    <nav class="tree" aria-label="Files of this review">
      <TreeDir node={root} {open} {current} {changed} ontoggle={toggle} onopen={choose} {counts} {marked} {tests} />
    </nav>
  {/if}
</section>

<style>
  .files { margin: 0 12px 16px; border: 1px solid var(--hair); border-radius: 12px; padding: 6px 8px 8px; }
  .head {
    display: flex; align-items: baseline; gap: 8px; width: 100%; background: none; border: 0; padding: 4px; color: var(--ink);
    text-align: left;
  }
  .chev { width: 10px; color: var(--sub); }
  h2 { font-size: 15px; margin: 0; }
  .sub { color: var(--sub); font-size: 12px; margin-left: auto; }
  .tree { max-height: 42vh; overflow: auto; margin-left: -12px; }
</style>
