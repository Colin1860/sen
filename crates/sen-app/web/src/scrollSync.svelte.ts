import type * as monaco from 'monaco-editor';
import { untrack } from 'svelte';

/** Whether before and after scroll together. On by default; kept for the session. */
export const scrollSync = $state({ on: true });

type Member = { editor: monaco.editor.IStandaloneCodeEditor; anchor: () => number };

/**
 * Scrolls the panes of one pair together. Each pane has an anchor line (its first changed
 * line); the panes keep those lines at the same height, so the two sides stay lined up even
 * when the whole files are shown and the change sits at different lines.
 */
export class ScrollPair {
  private members: Member[] = [];
  private busy = false;

  /** Adds a pane; returns the function that removes it. */
  join(editor: monaco.editor.IStandaloneCodeEditor, anchor: () => number): () => void {
    const m = { editor, anchor };
    this.members.push(m);
    const sub = editor.onDidScrollChange((e) => {
      if (e.scrollTopChanged || e.scrollLeftChanged) this.follow(m);
    });
    return () => {
      sub.dispose();
      this.members = this.members.filter((x) => x !== m);
    };
  }

  /** Lines the other panes up with this one. */
  follow(from: Member | monaco.editor.IStandaloneCodeEditor) {
    // Scroll events can fire inside a pane's effects (revealing a line); reading state here
    // must not make those effects depend on it.
    untrack(() => this.sync(from));
  }

  private sync(from: Member | monaco.editor.IStandaloneCodeEditor) {
    const src = 'editor' in from ? from : this.members.find((m) => m.editor === from);
    if (!src || this.busy || !scrollSync.on) return;
    this.busy = true;
    try {
      const offset = src.editor.getScrollTop() - src.editor.getTopForLineNumber(src.anchor());
      for (const m of this.members) {
        if (m === src) continue;
        m.editor.setScrollTop(m.editor.getTopForLineNumber(m.anchor()) + offset);
        m.editor.setScrollLeft(src.editor.getScrollLeft());
      }
    } finally {
      this.busy = false;
    }
  }

  /** After turning syncing back on: line everything up with the first pane. */
  realign() {
    if (this.members[0]) this.follow(this.members[0]);
  }
}
