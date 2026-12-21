// How changes are described. Facts stay plain; whimsy lives elsewhere.
import type { Caveat, Change, Churn, Effect, Evidence, How, PanicCause, Region } from './api';

export type Group = 'changelog' | 'reading' | 'movedChanged' | 'imports' | 'ci' | 'moved' | 'looks';

/** CI configuration: GitHub, GitLab, CircleCI, Buildkite, Azure, Jenkins, Woodpecker. */
export function isCi(path: string): boolean {
  return (
    /^\.github\/workflows\/[^/]+\.ya?ml$/.test(path) ||
    /^\.github\/actions\//.test(path) ||
    /(^|\/)\.gitlab-ci\.ya?ml$/.test(path) ||
    /^\.gitlab\/ci\//.test(path) ||
    /^\.(circleci|buildkite|woodpecker)\//.test(path) ||
    /^\.woodpecker\.ya?ml$/.test(path) ||
    /^azure-pipelines\.ya?ml$/.test(path) ||
    /(^|\/)Jenkinsfile$/.test(path)
  );
}

export function groupOf(c: Change): Group {
  if (c.kind === 'changelog') return 'changelog';
  if ([...c.after, ...c.before].some((r) => isCi(r.path))) return 'ci';
  switch (c.verdict.kind) {
    case 'Unexplained':
      return importsOnly(c) ? 'imports' : 'reading';
    case 'MovedEdited':
      return 'movedChanged';
    case 'Moved':
    case 'Reordered':
      return 'moved';
    default:
      return 'looks';
  }
}

export const groupTitles: Record<Group, string> = {
  changelog: 'Changelog',
  reading: 'Needs reading',
  movedChanged: 'Moved and changed',
  imports: 'Only imports',
  ci: 'CI',
  moved: 'Moved',
  looks: 'Cosmetics',
};

export const fileName = (p: string) => p.split('/').pop() ?? p;

const changedCount = (rs: Region[]) =>
  rs.flatMap((r) => r.changed).reduce((n, l) => n + l.end - l.start + 1, 0);

function mainRegion(c: Change): Region | undefined {
  return c.after.find((r) => r.changed.length) ?? c.before.find((r) => r.changed.length) ?? c.after[0] ?? c.before[0];
}

// Rust keywords for the kinds sem-core reports; other kinds show the bare name.
export const KIND_WORD: Record<string, string> = {
  function: 'fn', method: 'fn', impl: 'impl', module: 'mod', struct: 'struct', enum: 'enum',
  trait: 'trait', const: 'const', static: 'static', type: 'type', type_alias: 'type', macro: 'macro', union: 'union',
  class: 'class',
};

/** The item's name with what it is: "fn rotate", "impl Vector<In, Time>", "[[bench]] #1". */
export function name(c: Change): string {
  if (!c.label) {
    const r = mainRegion(c);
    if (r && lifecycle(c)) return fileName(r.path);
    return r ? `${fileName(r.path)}, outside items` : 'outside items';
  }
  const table = c.kind === 'array_table' && c.label.match(/^(.*)\/(\d+)$/);
  if (table) return `[[${table[1]}]] #${Number(table[2]) + 1}`;
  const word = c.kind ? KIND_WORD[c.kind] : undefined;
  return word ? `${word} ${c.label}` : c.label;
}

/** Where the item sits, "in tests::length_vectors", or null at the top level. */
export function context(c: Change): string | null {
  if (!c.parent) return null;
  return `in ${c.parent.split('::').slice(-2).join('::')}`;
}

/** Whether a change takes an item away or adds one, for a tag that stands out. */
export function lifecycle(c: Change): 'removed' | 'new' | null {
  if (c.verdict.kind !== 'Unexplained' || c.kind === 'changelog' || c.kind === 'lock file' || importsOnly(c)) return null;
  // Only an item missing on one side is new or removed; one that only gained or lost
  // lines is still there on both.
  if (!c.after.length) return 'removed';
  if (!c.before.length) return 'new';
  return null;
}

export type Tag = { cls: 'removed' | 'new' | 'moved' | 'imports'; word: string };

// What a new or removed item is called in its tag.
const KIND_NOUN: Record<string, string> = {
  function: 'function', method: 'method', impl: 'impl', module: 'module', struct: 'struct', enum: 'enum', union: 'union',
  trait: 'trait', const: 'constant', constant: 'constant', static: 'static', type: 'type', type_alias: 'type',
  macro: 'macro', macro_definition: 'macro', class: 'class', section: 'section', heading: 'section', property: 'key',
  array_table: 'entry',
};

/** Whether the item is itself a test, not just a helper among tests. */
export function isTest(c: Change): boolean {
  const why = testWhy(c);
  if (!why || (c.kind !== 'function' && c.kind !== 'method')) return false;
  if (why.startsWith('marked ')) return !why.includes('cfg(test)') && !why.includes('bench');
  return /^test/i.test(c.label ?? '');
}

/** What a new or removed change is: a whole file, a test, a function... Lines outside items
 *  are missing on one side only when the file is. */
function noun(c: Change): string {
  if (!c.label) return 'file';
  if (isTest(c)) return 'test';
  return (c.kind && KIND_NOUN[c.kind]) || 'item';
}

/** The tag next to a change's name: what sen recognised about it, at a glance. */
export function tagOf(c: Change): Tag | null {
  const life = lifecycle(c);
  if (life) return { cls: life, word: `${life === 'removed' ? 'Removed' : 'New'} ${noun(c)}` };
  if (c.verdict.kind === 'MovedEdited') return { cls: 'moved', word: 'Moved and changed' };
  if (c.verdict.kind === 'Unexplained' && importsOnly(c)) return { cls: 'imports', word: 'Only imports' };
  return null;
}

/** The small line under a change in the sidebar. */
export function subtitle(c: Change): string {
  const where = context(c);
  return where ? `${where} · ${place(c)}` : place(c);
}

function place(c: Change): string {
  const v = c.verdict;
  const from = c.before[0]?.path;
  const to = c.after[0]?.path;
  switch (v.kind) {
    case 'Moved':
    case 'MovedEdited':
      return from && to && from !== to ? `${fileName(from)} to ${fileName(to)}` : `within ${fileName(to ?? from ?? '')}`;
    case 'Renamed': {
      const own = v.renames.find((r) => r.after === c.label) ?? v.renames[0];
      return own ? `renamed from ${own.before}` : 'renamed';
    }
    case 'Cosmetic':
      return `${fileName(to ?? from ?? '')}, formatting`;
    case 'Reordered':
      return `${fileName(to ?? from ?? '')}, reordered`;
    default: {
      const n = changedCount(c.before) + changedCount(c.after);
      const file = fileName(mainRegion(c)?.path ?? '');
      if (importsOnly(c)) return file;
      if (!c.label && lifecycle(c)) {
        // The name is the file's; the lines are only those no item covers.
        const dir = (mainRegion(c)?.path ?? '').split('/').slice(0, -1).join('/');
        return `${dir ? `in ${dir}, ` : ''}${n} lines outside items`;
      }
      if (!c.after.some((r) => r.changed.length)) return file;
      if (!c.before.some((r) => r.changed.length)) return `${file}, ${n} lines`;
      return `${file}, ${n} lines`;
    }
  }
}

/** Heading and one line under it, for the change view. */
export function headline(c: Change): [string, string] {
  const v = c.verdict;
  const n = name(c);
  const to = fileName(c.after[0]?.path ?? '');
  switch (v.kind) {
    case 'Moved':
      return [
        c.before[0]?.path !== c.after[0]?.path ? `${n} moved to ${to}` : `${n} moved`,
        v.evidence === 'SameText' ? 'Every line has the same text.' : 'Same code; only formatting differs.',
      ];
    case 'Reordered':
      return [`${n} reordered`, 'Same code in another order.'];
    case 'MovedEdited':
      return [
        n,
        c.before[0]?.path !== c.after[0]?.path
          ? `Moved from ${fileName(c.before[0]?.path ?? '')} to ${to}, and edited on the way. Read the changed lines.`
          : 'Moved within the file, and edited on the way. Read the changed lines.',
      ];
    case 'Renamed':
      return [`${n}: renamed`, 'Same code apart from the names below.'];
    case 'Cosmetic':
      return [`${n}: formatting only`, 'Only whitespace, line breaks, trailing commas or comments differ.'];
    case 'Unexplained':
      // The Removed / New tag next to the heading says the rest.
      if (lifecycle(c)) return [n, 'Needs reading.'];
      if (importsOnly(c)) return [n, 'Only use lines changed. Check what the names now refer to.'];
      if (!c.after.some((r) => r.changed.length)) return [`${n}: lines removed`, 'Needs reading.'];
      if (!c.before.some((r) => r.changed.length)) return [`${n}: lines added`, 'Needs reading.'];
      return [`${n} changed`, 'Needs reading.'];
  }
}

const evidenceWords: Record<Evidence, string> = {
  SameText: 'Every line matches the old version.',
  SameTokens: 'The code is the same token for token; comments and layout may differ.',
  SameAst: 'The syntax tree is the same.',
  SameValue: 'The parsed value is the same.',
  SameDerivation: 'It builds the same derivation.',
};

export type Fact = { head: string; text: string };

/** "What to know": how the verdict was reached, and what to check. */
export function facts(c: Change): Fact[] {
  const v = c.verdict;
  const out: Fact[] = [];
  switch (v.kind) {
    case 'Unexplained':
      if (c.kind === 'changelog') {
        out.push({ head: 'Changelog', text: 'What the change says it does. sen does not check it against the code.' });
        break;
      }
      if (importsOnly(c)) break;
      out.push({ head: 'Not checked', text: 'No check explains these lines.' });
      break;
    case 'MovedEdited':
      {
        const h = c.hints.find((h) => h.kind === 'EditedInMove');
        const n = h?.kind === 'EditedInMove' ? [...h.before, ...h.after].reduce((k, l) => k + l.end - l.start + 1, 0) : 0;
        out.push({
          head: 'Moved',
          text: h
            ? `The code also changed on the way: ${n} line${n === 1 ? '' : 's'}, marked as removed before and as added after, with a bar on the left. The rest only moved.`
            : 'The code also changed on the way. Read it like a new edit.',
        });
      }
      break;
    case 'Renamed':
      for (const r of v.renames) out.push({ head: 'Renamed', text: `${r.before} is now ${r.after}.` });
      break;
    default:
      out.push({ head: v.evidence === 'SameText' ? 'Same text' : 'Same code', text: evidenceWords[v.evidence] });
  }
  if ('caveats' in v) for (const k of v.caveats) out.push(...caveatFacts(k));
  for (const h of c.hints) {
    if (h.kind === 'ImportsOnly') {
      out.unshift({ head: 'Only imports', text: 'Every changed line is a use line. Nothing else here changed.' });
      for (const u of h.added) out.push({ head: 'Added', text: u });
      for (const u of h.removed) out.push({ head: 'Removed', text: u });
    }
    if (h.kind === 'Test') out.push({ head: 'Test code', text: `${h.why[0].toUpperCase()}${h.why.slice(1)}.` });
  }
  return out;
}

/** Why a change is test code, or null when it is not. */
export function testWhy(c: Change): string | null {
  for (const h of c.hints) if (h.kind === 'Test') return h.why;
  return null;
}

const importsOnly = (c: Change) => c.hints.some((h) => h.kind === 'ImportsOnly');

function caveatFacts(k: Caveat): Fact[] {
  if (typeof k === 'object') {
    return k.ImportsChanged.map((i) => ({
      head: 'Check this',
      text:
        i.after && i.before
          ? `${i.name} now comes from ${i.after}. It was ${i.before} before.`
          : i.after
            ? `${i.name} is now imported from ${i.after}. It was not imported before.`
            : `${i.name} is no longer imported here. It was ${i.before} before.`,
    }));
  }
  const words: Record<string, string> = {
    GlobImportsChanged: 'The * imports differ between the old and new place.',
    RelativePathsMoved: 'It uses self:: or super::, which now point to another module.',
    ImportsUnknown: 'Imports could not be compared: a file did not parse.',
    AttributesChanged: 'Attributes around it changed.',
    VisibilityChanged: 'Its visibility changed.',
    InsideMacro: 'A renamed name is used inside a macro, which may treat it differently.',
    OrderMatters: 'Order matters here.',
  };
  return [{ head: 'Check this', text: words[k] ?? k }];
}

/** "line 3" or "lines 3–5". */
export const lineRange = (start: number, end: number) => (start === end ? `line ${start}` : `lines ${start}–${end}`);

const day = (t: number) => new Date(t * 1000).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' });

/** How often the item changed before this review, as a fact. */
export function churnFact(c: Churn): Fact {
  const months = Math.round((Date.now() / 1000 - c.since) / (30.4 * 86400));
  const period = `in the last ${months} months`;
  if (c.commits === 0) return { head: 'History', text: `Not changed ${period} before this review.` };
  const times = c.commits === 1 ? 'once' : c.commits === 2 ? 'twice' : `${c.commits} times`;
  const more = c.truncated ? ` sen looked at the latest ${c.looked_at} commits of the file only.` : '';
  return { head: 'History', text: `Changed ${times} ${period} before this review, last on ${day(c.latest[0])}.${more}` };
}

export const HOW_WORD: Record<How, string> = {
  calls: 'calls it',
  may_call: 'calls it or a twin',
  through_trait: 'calls it through a trait',
  mentions: 'names it',
  possibly: 'calls something of this name',
};

// Effects.

const PANIC_WORD: Record<PanicCause, string> = {
  bounds: 'index out of bounds',
  unwrap: 'unwrap or expect fails',
  poisoned: 'lock poisoned',
  arithmetic: 'overflow or division by zero',
  explicit: 'panic!, assert! or unreachable!',
};

/** Type and function paths without their modules: `HashMap<u32, String>`. */
export const shortType = (t: string) => t.replace(/\b[a-z_][a-z0-9_]*::/g, '');

/** A long function path, shortened to its last two segments outside generics. */
export function shortFn(name: string): string {
  let depth = 0;
  const cut: number[] = [];
  for (let i = 0; i < name.length - 1; i++) {
    const c = name[i];
    if (c === '<') depth++;
    else if (c === '>') depth--;
    else if (depth === 0 && c === ':' && name[i + 1] === ':') cut.push(i);
  }
  return cut.length > 1 ? name.slice(cut[cut.length - 2] + 2) : name;
}

const SYSCALL_DOES: Record<string, string> = {
  sleep: 'sleeps',
  'file I/O': 'does file I/O',
  network: 'uses the network',
  'stdout or stderr': 'writes to stdout or stderr',
  process: 'starts or talks to a process',
  clock: 'reads the clock',
  'spawns a thread': 'spawns a thread',
  'operating system': 'calls the operating system',
};
const WAIT_DOES: Record<string, string> = {
  'condition variable': 'waits on a condition variable',
  'channel receive': 'waits for a channel message',
  'channel send (may block when full)': 'sends on a channel, which can block when it is full',
  'joins a thread': 'waits for a thread to finish',
  'one-time initialisation': 'may wait for a one-time initialisation',
  barrier: 'waits at a barrier',
  'parks the thread': 'parks the thread',
};

/** What code does, as a phrase: "takes Mutex<u64>", "writes to stdout or stderr". */
export function doesText(e: Effect): string {
  switch (e.kind) {
    case 'lock': {
      const what = `${e.primitive}${e.of ? `<${shortType(e.of)}>` : ''}`;
      return e.blocking ? `takes ${what}` : `tries ${what} without waiting`;
    }
    case 'wait':
      return WAIT_DOES[e.what] ?? `waits: ${e.what}`;
    case 'syscall':
      return SYSCALL_DOES[e.what] ?? `makes a system call (${e.what})`;
    case 'panic':
      return `can panic: ${PANIC_WORD[e.cause]}`;
    case 'alloc':
      return e.what === 'heap memory' ? 'allocates' : `allocates: ${e.what}`;
    case 'unknown':
      return `cannot tell: ${shortType(e.why)}`;
  }
}

/** What changed inside a critical section, after its lock's name: ": now also sleeps". */
export function criticalChange(c: { added: Effect[]; removed: Effect[] }): string {
  const parts: string[] = [];
  if (c.added.length) parts.push(`now also ${c.added.map(doesText).join(', ')}`);
  if (c.removed.length) parts.push(`no longer ${c.removed.map(doesText).join(', ')}`);
  return parts.length ? `: ${parts.join('; ')}` : '';
}
