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
export type Hint =
  | { kind: 'ImportsOnly'; removed: string[]; added: string[] }
  /** Lines that differ between the two copies of code that moved and changed. */
  | { kind: 'EditedInMove'; before: Lines[]; after: Lines[] }
  | { kind: 'Test'; why: string };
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
  /** The repository's folder name. */
  repo: string;
  /** The branch the checkout is on, if any. */
  branch: string | null;
  /** Commits in base..head. */
  commits: number | null;
  backend: string | null;
  files: { old_path: string | null; new_path: string | null; status: string }[];
  skipped: { path: string; reason: string }[];
  changes: Change[];
  /** One id per change, same order; read marks are kept by these. */
  change_ids: string[];
};
export type Rev = 'base' | 'head';
export type GrepHit = { path: string; line: number; text: string };

// The per-run token comes in the URL fragment, which the browser never sends to a server.
const token = new URLSearchParams(location.hash.slice(1)).get('t') ?? '';

// Two kinds of call. Reads resolve to data and throw on failure (a 404 may mean "none").
// Actions resolve to an error message for the reader, or null when they worked.

async function request(method: string, path: string, body?: unknown, params: Record<string, string> = {}) {
  const q = new URLSearchParams(params).toString();
  return fetch(`./api/${path}${q ? `?${q}` : ''}`, {
    method,
    headers: { 'x-sen-token': token, ...(body === undefined ? {} : { 'content-type': 'application/json' }) },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
}

/** A read; `null` on 404 when `missing` says that means "none". */
async function read(path: string, params?: Record<string, string>, missing?: 'null'): Promise<Response | null> {
  const res = await request('GET', path, undefined, params);
  if (res.status === 404 && missing) return null;
  if (!res.ok) throw new Error(`${path}: ${res.status} ${await res.text()}`);
  return res;
}
const readJson = async <T>(path: string, params?: Record<string, string>): Promise<T> =>
  (await read(path, params))!.json();

/** An action: an error message, or null. */
async function act(method: string, path: string, body?: unknown): Promise<string | null> {
  const res = await request(method, path, body);
  return res.ok ? null : (await res.text()) || `${res.status}`;
}

/** The review open now, or null when none is (the dashboard). */
export async function report(): Promise<Report | null> {
  return (await read('report', undefined, 'null'))?.json() ?? null;
}

const files = new Map<string, Promise<string | null>>();

/** Forget cached files, when another review is opened. */
export function clearCache() {
  files.clear();
}

/** A file's text at base or head; `null` if it does not exist there. Cached. */
export function file(rev: Rev, path: string): Promise<string | null> {
  const key = `${rev}:${path}`;
  if (!files.has(key)) files.set(key, read('file', { rev, path }, 'null').then((r) => r?.text() ?? null));
  return files.get(key)!;
}

export const fileList = (rev: Rev) => readJson<string[]>('files', { rev });
export const search = (rev: Rev, q: string) =>
  readJson<{ hits: GrepHit[]; truncated: boolean }>('search', { rev, q });

export type Prefs = { theme: string | null };
export const prefs = () => readJson<Prefs>('prefs');
export const savePrefs = (p: Prefs) => act('PUT', 'prefs', p);

export type Checkout = { head: string | null; at_review_head: boolean; uncommitted: string[] };
export const checkout = () => readJson<Checkout>('checkout');

/** Opens VS Code on the user's own checkout. */
export const openInEditor = (path: string, line: number) => act('POST', 'open', { path, line });

export type Marks = { saved: boolean; read: string[] };
export const marks = () => readJson<Marks>('marks');
export const setMark = (id: string, read: boolean) => act('POST', 'marks', { id, read });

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
export const reviews = () => readJson<ReviewList>('reviews');
/** Opens a past review at its latest version. */
export const openReview = (id: number) => act('POST', `reviews/${id}/open`);
export const archiveReview = (id: number, archived: boolean) => act('POST', `reviews/${id}/archive`, { archived });
export const deleteReview = (id: number) => act('DELETE', `reviews/${id}`);

/** Whether a review has new commits; asks GitLab for an MR. An error message on failure. */
export async function fresh(id: number): Promise<{ head: string; changed: boolean } | string> {
  const res = await request('GET', `reviews/${id}/fresh`);
  return res.ok ? res.json() : await res.text();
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

export const notes = () => readJson<NoteList>('notes');
export const addNote = (body: string, at: NoteLines | null) => act('POST', 'notes', { body, at });
export const updateNote = (id: number, change: { body?: string; state?: 'open' | 'done' }) =>
  act('PUT', `notes/${id}`, change);
export const deleteNote = (id: number) => act('DELETE', `notes/${id}`);

// Who uses a change's item, and how often it changed before.

export type ItemRef = { name: string; kind: string; parent: string | null; path: string; start: number; end: number };
export type How = 'calls' | 'may_call' | 'through_trait' | 'mentions' | 'possibly';
export type Use = {
  item: ItemRef | null;
  path: string;
  lines: number[];
  how: How;
  /** There on both sides, only after (the change adds it), or only before. */
  status: 'kept' | 'new' | 'gone';
  rev: Rev;
};
export type Impact = {
  before: ItemRef | null;
  after: ItemRef | null;
  users: Use[];
  reach: { count: number; truncated: boolean; depth: number; items: [ItemRef, number][] } | null;
  coverage: { unresolved: number; calls: number } | null;
};
export const impact = (change: string) => readJson<{ available: boolean; impact: Impact | null }>('impact', { change });

export type Churn = { commits: number; latest: number[]; looked_at: number; truncated: boolean; since: number };
export const churn = (change: string) => readJson<Churn | null>('churn', { change });

export type Definition = {
  found: 'exact' | 'one_of' | 'by_name' | 'external' | 'nothing';
  why: string | null;
  targets: ItemRef[];
  truncated: boolean;
};
export const definition = (rev: Rev, path: string, line: number, name: string) =>
  readJson<Definition>('definition', { rev, path, line: String(line), name });

// Effects (built on request, once per review).

export type PanicCause = 'bounds' | 'unwrap' | 'poisoned' | 'arithmetic' | 'explicit';
export type Effect =
  | { kind: 'lock'; primitive: string; of: string | null; blocking: boolean }
  | { kind: 'wait'; what: string }
  | { kind: 'syscall'; what: string }
  | { kind: 'panic'; cause: PanicCause }
  | { kind: 'alloc'; what: string }
  | { kind: 'unknown'; why: string };
export type Site = { effect: Effect; line: number; via: string[] };
export type Held = { lock: Effect; line: number; released: boolean; until: number[]; under: Site[] };
export type FxStatus = 'kept' | 'new' | 'gone';
export type FxRow = { effect: Effect; status: FxStatus; before: Site[]; after: Site[] };
export type HeldRow = {
  lock: string;
  status: FxStatus;
  before: Held | null;
  after: Held | null;
  added: Effect[];
  removed: Effect[];
};
export type ChangeEffects = { compiled: [boolean | null, boolean | null]; rows: FxRow[]; held: HeldRow[] };
export type Order = { first: string; second: string; function: string; file: string | null; line: number };
export type Critical = { lock: string; status: FxStatus; added: Effect[]; removed: Effect[] };
export type Changed = { change: string; new: Effect[]; gone: Effect[]; critical: Critical[] };
export type Overview = {
  changes: Changed[];
  conflicts: [Order, Order][];
  compared: number;
  not_compiled: number;
  built: string[];
};
export type EffectsState =
  | { state: 'idle'; rust: boolean }
  | { state: 'running'; steps: string[] }
  | { state: 'needs_network'; message: string }
  | { state: 'failed'; message: string }
  | { state: 'done'; overview: Overview };

export const effectsStatus = () => readJson<EffectsState>('effects/status');
export async function buildEffects(online: boolean): Promise<EffectsState | string> {
  const res = await request('POST', 'effects/build', { online });
  return res.ok ? res.json() : (await res.text()) || `${res.status}`;
}
export const changeEffects = (change: string) => readJson<ChangeEffects | null>('effects', { change });
