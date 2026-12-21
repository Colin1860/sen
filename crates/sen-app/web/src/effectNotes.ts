// One change's effects, placed on the code: a note at the end of each line that does
// something, and a bar beside each critical section.

import type { ChangeEffects, FxStatus, Held, HeldRow, Rev } from './api';
import { doesText, shortFn, shortType } from './words';

export type LineNote = { line: number; text: string; status: FxStatus; hover: string };
export type Section = { start: number; end: number; lock: string; changed: boolean; hover: string };
export type Placed = { notes: LineNote[]; sections: Section[] };

const lockOf = (h: HeldRow) => shortType(h.lock);

function sectionsOf(e: ChangeEffects, rev: Rev, itemEnd: number): Section[] {
  const out: Section[] = [];
  for (const h of e.held) {
    const held: Held | null = rev === 'base' ? h.before : h.after;
    if (!held) continue;
    const end = held.until.length ? Math.max(...held.until) : itemEnd;
    const changed = h.status !== 'kept' || h.added.length > 0 || h.removed.length > 0;
    const lines = [`Critical section: ${lockOf(h)} is held from line ${held.line}`];
    lines.push(held.released ? `to line ${end}.` : 'and can still be held when the function returns.');
    const diff = rev === 'base' ? h.removed : h.added;
    if (diff.length) lines.push(`${rev === 'base' ? 'Done here only before' : 'Newly done here'}: ${diff.map(doesText).join(', ')}.`);
    out.push({ start: held.line, end: Math.max(held.line, end), lock: lockOf(h), changed, hover: lines.join(' ') });
  }
  return out;
}

/** Notes and sections for one side of a change. `itemEnd`: the last line of its item. */
export function place(e: ChangeEffects | null, rev: Rev, itemEnd: number): Placed {
  if (!e) return { notes: [], sections: [] };
  const sections = sectionsOf(e, rev, itemEnd);
  const notes: LineNote[] = [];
  for (const r of e.rows) {
    // An effect only before is shown on the before side, one only after on the after side.
    if ((r.status === 'gone' && rev === 'head') || (r.status === 'new' && rev === 'base')) continue;
    // Calls sen could not follow are listed below the code, not on every line.
    if (r.effect.kind === 'unknown' && r.status === 'kept') continue;
    for (const s of rev === 'base' ? r.before : r.after) {
      const inside = sections.filter((c) => c.start < s.line && s.line <= c.end && !(r.effect.kind === 'lock' && c.start === s.line));
      let text = doesText(r.effect);
      if (inside.length) text += ` while holding ${inside.map((c) => c.lock).join(' and ')}`;
      const word = r.status === 'new' ? 'New: ' : r.status === 'gone' ? 'No longer: ' : '';
      const hover = s.via.length ? `Through ${s.via.map((v) => shortType(shortFn(v))).join(' → ')}` : 'Right here';
      notes.push({ line: s.line, text: word + text, status: r.status, hover });
    }
  }
  return { notes, sections };
}
