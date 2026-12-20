// Where the page is, kept in the URL fragment next to the token so that reload, back and
// forward all work: `#t=…&c=3` for a change, `#t=…&v=browse&rev=head&p=src/a.rs&l=12` for a file.
import type { Rev } from './api';

export type View =
  | { kind: 'home' }
  | { kind: 'notes' }
  | { kind: 'review'; change: number }
  | { kind: 'browse'; rev: Rev; path: string | null; line: number | null };

export function read(): View {
  const p = new URLSearchParams(location.hash.slice(1));
  if (p.get('v') === 'home') return { kind: 'home' };
  if (p.get('v') === 'notes') return { kind: 'notes' };
  if (p.get('v') === 'browse') {
    const rev: Rev = p.get('rev') === 'base' ? 'base' : 'head';
    const line = Number(p.get('l'));
    return { kind: 'browse', rev, path: p.get('p') || null, line: line > 0 ? line : null };
  }
  return { kind: 'review', change: Math.max(0, Number(p.get('c')) || 0) };
}

/** `push` adds a history entry (moving to another place); otherwise the current one is replaced. */
export function write(v: View, push: boolean) {
  const old = new URLSearchParams(location.hash.slice(1));
  const p = new URLSearchParams();
  p.set('t', old.get('t') ?? '');
  if (v.kind === 'home' || v.kind === 'notes') {
    p.set('v', v.kind);
  } else if (v.kind === 'review') {
    p.set('c', String(v.change));
  } else {
    p.set('v', 'browse');
    p.set('rev', v.rev);
    if (v.path) p.set('p', v.path);
    if (v.line) p.set('l', String(v.line));
  }
  const url = `#${p}`;
  if (url === location.hash) return;
  if (push) history.pushState(null, '', url);
  else history.replaceState(null, '', url);
}

export type TreeNode = { name: string; path: string; dirs: TreeNode[]; files: string[] };

/** Folders first, then files, both by name. */
export function tree(paths: string[]): TreeNode {
  const root: TreeNode = { name: '', path: '', dirs: [], files: [] };
  for (const p of paths) {
    const parts = p.split('/');
    let node = root;
    for (const part of parts.slice(0, -1)) {
      let next = node.dirs.find((d) => d.name === part);
      if (!next) {
        next = { name: part, path: node.path ? `${node.path}/${part}` : part, dirs: [], files: [] };
        node.dirs.push(next);
      }
      node = next;
    }
    node.files.push(p);
  }
  const sort = (n: TreeNode) => {
    n.dirs.sort((a, b) => a.name.localeCompare(b.name));
    n.files.sort((a, b) => a.localeCompare(b));
    n.dirs.forEach(sort);
  };
  sort(root);
  return root;
}
