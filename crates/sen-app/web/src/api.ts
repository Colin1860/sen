// Types mirror the JSON from `sen --json` and the server's /api routes.

export type Lines = { start: number; end: number };
export type Region = { path: string; item: Lines; changed: Lines[] };
export type Relation =
  | 'Same' | 'Moved' | 'Renamed' | 'Reordered' | 'Edited' | 'Extracted' | 'Inlined' | 'Added' | 'Deleted';
export type Evidence = 'SameText' | 'SameTokens' | 'SameAst' | 'SameValue' | 'SameDerivation';
export type ImportChange = { name: string; before: string | null; after: string | null };
export type Caveat =
  | { ImportsChanged: ImportChange[] }
  | 'GlobImportsChanged' | 'RelativePathsMoved' | 'ImportsUnknown'
  | 'AttributesChanged' | 'VisibilityChanged' | 'InsideMacro' | 'OrderMatters';
export type Rename = { before: string; after: string };
export type Verdict =
  | { kind: 'Unexplained'; claimed: Relation | null }
  | { kind: 'MovedEdited' }
  | { kind: 'Moved'; evidence: Evidence; caveats: Caveat[] }
  | { kind: 'Reordered'; evidence: Evidence; caveats: Caveat[] }
  | { kind: 'Renamed'; renames: Rename[]; caveats: Caveat[] }
  | { kind: 'Cosmetic'; evidence: Evidence; caveats: Caveat[] };
export type Change = {
  label: string | null;
  /** The backend's word for the item: "function", "impl", "module", "heading", ... */
  kind: string | null;
  /** The item it sits in, `::`-separated: "tests::length_vectors". */
  parent: string | null;
  before: Region[];
  after: Region[];
  verdict: Verdict;
  /** Checked facts that do not change the verdict. */
  hints: Hint[];
};
export type Hint = { kind: 'ImportsOnly'; removed: string[]; added: string[] };
export type MergeRequest = {
  iid: number;
  title: string;
  author: string;
  web_url: string;
  source_branch: string;
  target_branch: string;
};
export type Report = {
  title: string;
  mr: MergeRequest | null;
  base: string;
  head: string;
  backend: string | null;
  skipped: { path: string; reason: string }[];
  changes: Change[];
  /** One id per change, same order; read marks are kept by these. */
  change_ids: string[];
};
export type Rev = 'base' | 'head';
export type GrepHit = { path: string; line: number; text: string };

// The per-run token comes in the URL fragment, which the browser never sends to a server.
const token = new URLSearchParams(location.hash.slice(1)).get('t') ?? '';

async function get(path: string, params: Record<string, string> = {}): Promise<Response> {
  const q = new URLSearchParams(params).toString();
  const res = await fetch(`./api/${path}${q ? `?${q}` : ''}`, { headers: { 'x-sen-token': token } });
  if (!res.ok && res.status !== 404) throw new Error(`${path}: ${res.status} ${await res.text()}`);
  return res;
}

/** The review open now, or null when none is (the dashboard). */
export async function report(): Promise<Report | null> {
  const res = await get('report');
  return res.status === 404 ? null : res.json();
}

const files = new Map<string, Promise<string | null>>();

/** Forget cached files, when another review is opened. */
export function clearCache() {
  files.clear();
}

/** A file's text at base or head; `null` if it does not exist there. Cached. */
export function file(rev: Rev, path: string): Promise<string | null> {
  const key = `${rev}:${path}`;
  if (!files.has(key)) {
    files.set(key, get('file', { rev, path }).then((r) => (r.status === 404 ? null : r.text())));
  }
  return files.get(key)!;
}

export async function fileList(rev: Rev): Promise<string[]> {
  return (await get('files', { rev })).json();
}

export async function search(rev: Rev, q: string): Promise<{ hits: GrepHit[]; truncated: boolean }> {
  return (await get('search', { rev, q })).json();
}

export type Prefs = { theme: string | null; quiet: boolean };

export async function prefs(): Promise<Prefs> {
  return (await get('prefs')).json();
}

export async function savePrefs(p: Prefs): Promise<void> {
  await fetch('./api/prefs', {
    method: 'PUT',
    headers: { 'x-sen-token': token, 'content-type': 'application/json' },
    body: JSON.stringify(p),
  });
}

export type Checkout = { head: string | null; at_review_head: boolean; uncommitted: string[] };

export async function checkout(): Promise<Checkout> {
  return (await get('checkout')).json();
}

/** Opens VS Code on the user's own checkout. Resolves to an error message, or null. */
export async function openInEditor(path: string, line: number): Promise<string | null> {
  const res = await fetch('./api/open', {
    method: 'POST',
    headers: { 'x-sen-token': token, 'content-type': 'application/json' },
    body: JSON.stringify({ path, line }),
  });
  return res.ok ? null : await res.text();
}

export type Marks = { saved: boolean; read: string[] };

export async function marks(): Promise<Marks> {
  return (await get('marks')).json();
}

export async function setMark(id: string, read: boolean): Promise<void> {
  const res = await fetch('./api/marks', {
    method: 'POST',
    headers: { 'x-sen-token': token, 'content-type': 'application/json' },
    body: JSON.stringify({ id, read }),
  });
  if (!res.ok) throw new Error(`saving read mark: ${res.status} ${await res.text()}`);
}

export type ReviewItem = {
  id: number;
  kind: 'mr' | 'range';
  title: string;
  repo: string;
  url: string | null;
  head: string;
  total: number;
  read: number;
  first_opened: number;
  last_opened: number;
  archived: boolean;
  open_notes: number;
};
export type ReviewList = { saved: boolean; current: number | null; reviews: ReviewItem[] };

export async function reviews(): Promise<ReviewList> {
  return (await get('reviews')).json();
}

async function post(path: string, body?: unknown): Promise<string | null> {
  const res = await fetch(`./api/${path}`, {
    method: 'POST',
    headers: { 'x-sen-token': token, 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return res.ok ? null : await res.text();
}

export type NoteAnchor = {
  side: 'before' | 'after';
  path: string;
  start: number;
  end: number;
  text: string;
  item: string | null;
  kind: string | null;
  parent: string | null;
};
export type Placement =
  | { status: 'here' | 'moved' | 'changed'; path: string; start: number; end: number }
  | { status: 'lost' };
export type Note = {
  id: number;
  body: string;
  state: 'open' | 'done';
  created: number;
  updated: number;
  anchor: NoteAnchor | null;
  place: Placement | null;
};
export type NoteList = { saved: boolean; notes: Note[] };
export type NoteLines = { side: Rev; path: string; start: number; end: number };

export async function notes(): Promise<NoteList> {
  const res = await fetch('./api/notes', { headers: { 'x-sen-token': token } });
  if (res.status === 404) return { saved: false, notes: [] };
  if (!res.ok) throw new Error(`loading notes: ${res.status} ${await res.text()}`);
  return res.json();
}

async function send(method: string, path: string, body?: unknown): Promise<Response> {
  return fetch(`./api/${path}`, {
    method,
    headers: { 'x-sen-token': token, 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
}

/** Resolves to an error message, or null. */
export async function addNote(body: string, at: NoteLines | null): Promise<string | null> {
  const res = await send('POST', 'notes', { body, at });
  return res.ok ? null : await res.text();
}
export async function updateNote(id: number, change: { body?: string; state?: 'open' | 'done' }): Promise<string | null> {
  const res = await send('PUT', `notes/${id}`, change);
  return res.ok ? null : await res.text();
}
export async function deleteNote(id: number): Promise<string | null> {
  const res = await send('DELETE', `notes/${id}`);
  return res.ok ? null : await res.text();
}

/** Opens a past review at its latest version. Resolves to an error message, or null. */
export const openReview = (id: number) => post(`reviews/${id}/open`);
export const archiveReview = (id: number, archived: boolean) => post(`reviews/${id}/archive`, { archived });

/** Whether a review has new commits; asks GitLab for an MR. */
export async function fresh(id: number): Promise<{ head: string; changed: boolean } | string> {
  const res = await fetch(`./api/reviews/${id}/fresh`, { headers: { 'x-sen-token': token } });
  return res.ok ? res.json() : await res.text();
}
