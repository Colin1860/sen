// Pure logic for notes: where one is now, which change it belongs to, and the markdown copy.
// The server places each note on the version on screen; this only reads that.
import type { Lines, Note, Region, Report, Rev } from './api';

export const sideOf = (n: Note): Rev => (n.anchor?.side === 'before' ? 'base' : 'head');

/** Where a note is on the version on screen, unless it was not found. */
export const placed = (n: Note): (Lines & { path: string }) | null =>
  n.place && n.place.status !== 'lost' ? n.place : null;

export const overlaps = (a: Lines, b: Lines) => a.start <= b.end && b.start <= a.end;

/**
 * The change a note belongs to: of the regions on its side around its lines (where it is now,
 * or where it was written if not found), one whose changed lines it touches, then the
 * smallest. -1 if none.
 */
export function changeOf(report: Report, n: Note): number {
  const at = placed(n) ?? n.anchor;
  if (!at) return -1;
  const rev = sideOf(n);
  let best = -1;
  let score = Infinity;
  report.changes.forEach((c, i) => {
    for (const r of rev === 'base' ? c.before : c.after) {
      if (r.path !== at.path || !overlaps(at, r.item)) continue;
      const s = (r.changed.some((l) => overlaps(l, at)) ? 0 : 1e9) + (r.item.end - r.item.start);
      if (s < score) [best, score] = [i, s];
    }
  });
  return best;
}

/** Lines with a note in a region's file on its side; only those inside its item unless `all`. */
export function notedLines(notes: Note[], r: Region, rev: Rev, all: boolean): Lines[] {
  return notes.flatMap((n) => {
    const p = placed(n);
    return p && sideOf(n) === rev && p.path === r.path && (all || overlaps(p, r.item)) ? [{ start: p.start, end: p.end }] : [];
  });
}

/** All notes as markdown, for pasting into GitLab or a message. */
export function toMarkdown(report: Report, notes: Note[]): string {
  const lines = (s: number, e: number) => (s === e ? `${s}` : `${s}-${e}`);
  const out = [`## Notes on ${report.title}`, ''];
  if (report.mr) out.push(report.mr.web_url, '');
  for (const n of notes) {
    const p = placed(n);
    const a = n.anchor;
    let where = 'Overall';
    if (a && p) where = `\`${p.path}:${lines(p.start, p.end)}\`${sideOf(n) === 'base' ? ' (before)' : ''}`;
    else if (a) where = `\`${a.path}:${lines(a.start, a.end)}\` at ${a.side} of an older version (code not found now)`;
    const body = n.body.replace(/\n/g, '\n  ');
    const done = n.state === 'done';
    out.push(`- ${done ? '~~' : ''}${where}${done ? '~~ (done)' : ''}: ${body}`);
  }
  return out.join('\n') + '\n';
}
