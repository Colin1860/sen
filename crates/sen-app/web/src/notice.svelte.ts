// One short message at the bottom of the page, for errors and confirmations. Any part of
// the page can show one; it goes away after a while or when dismissed.

export const notice = $state<{ text: string | null }>({ text: null });

let timer: ReturnType<typeof setTimeout> | undefined;

export function showNotice(text: string) {
  notice.text = text;
  clearTimeout(timer);
  timer = setTimeout(() => (notice.text = null), 8000);
}

/** For actions that resolve to an error message or null. */
export const reportError = (err: string | null) => {
  if (err) showNotice(err);
};
