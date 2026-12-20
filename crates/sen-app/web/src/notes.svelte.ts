// Your notes on the review on screen: one shared state for every view that shows them.
import { addNote, notes as loadNotes, type Note, type NoteLines, type Report } from './api';
import { changeOf } from './notes';
import { showNotice } from './notice.svelte';

const NOT_SAVED = 'Notes cannot be kept: this review is not in sen’s store.';

class Notes {
  list = $state<Note[]>([]);
  /** Whether notes can be kept (the review is in sen's store). */
  saved = $state(false);
  /** A note being written: on lines (`at`), or on the whole review (`at` null). */
  draft = $state<{ at: NoteLines | null } | null>(null);
  report = $state<Report | null>(null);

  open = $derived(this.list.filter((n) => n.state === 'open').length);
  /** Note id to the index of the change it belongs to, -1 for none. */
  change = $derived(new Map(this.list.map((n) => [n.id, this.report ? changeOf(this.report, n) : -1])));

  /** Notes of the change at `index`. */
  of(index: number): Note[] {
    return this.list.filter((n) => this.change.get(n.id) === index);
  }

  /** Loads the notes of a newly opened review, or forgets them when none is open. */
  async load(report: Report | null) {
    this.report = report;
    this.draft = null;
    if (!report) {
      this.list = [];
      this.saved = false;
      return;
    }
    await this.refresh();
  }

  async refresh() {
    try {
      const n = await loadNotes();
      this.list = n.notes;
      this.saved = n.saved;
    } catch (e) {
      showNotice(String(e));
    }
  }

  /** After a note was changed elsewhere (done, edited, deleted). */
  changed = (err: string | null) => {
    if (err) showNotice(err);
    this.refresh();
  };

  start(at: NoteLines | null) {
    if (!this.saved) return showNotice(NOT_SAVED);
    this.draft = { at };
  }

  /** Saves the draft; whether it worked. */
  async save(text: string): Promise<boolean> {
    if (!this.draft || !text.trim()) return false;
    const err = await addNote(text, this.draft.at);
    if (err) {
      showNotice(err);
      return false;
    }
    this.draft = null;
    await this.refresh();
    return true;
  }
}

export const notes = new Notes();
