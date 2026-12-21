// How the changes of a review are ordered and shown, apart from their wording (words.ts).
import type { Change, Report } from './api';
import { groupOf, type Group } from './words';

// The changelog first: it says what the change means to do.
export const GROUPS: Group[] = ['changelog', 'reading', 'movedChanged', 'imports', 'ci', 'moved', 'looks'];

/** Changes with their index in the report, in sidebar order: by group, then as reported. */
export function inOrder(report: Report | null): (readonly [Change, number])[] {
  if (!report) return [];
  const all = report.changes.map((c, i) => [c, i] as const);
  return GROUPS.flatMap((g) => all.filter(([c]) => groupOf(c) === g));
}

/** Whether a change is shown crossing from one place to another (moved or reordered). */
export const crosses = (c: Change) =>
  (c.verdict.kind === 'Moved' || c.verdict.kind === 'Reordered') && c.before.length > 0 && c.after.length > 0;

/** Whether its lines are coloured as the same code (moved, renamed, cosmetic) rather than removed and added. */
export const sameCode = (c: Change) =>
  ['Moved', 'MovedEdited', 'Reordered', 'Renamed', 'Cosmetic'].includes(c.verdict.kind);
