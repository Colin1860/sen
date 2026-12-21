// The effects build of the review on screen, shared by the sidebar and the change view.

import { buildEffects, effectsStatus, type EffectsState } from './api';
import { showNotice } from './notice.svelte';

export const fx = $state<{ status: EffectsState | null; review: string }>({ status: null, review: '' });

let timer: ReturnType<typeof setTimeout> | undefined;

function poll() {
  clearTimeout(timer);
  const review = fx.review;
  effectsStatus()
    .then((s) => {
      if (review !== fx.review) return;
      fx.status = s;
      if (s.state === 'running') timer = setTimeout(poll, 600);
    })
    .catch((e) => showNotice(`Effects: ${e}`));
}

/** Follow the review `key` (base and head): reads its state, and keeps polling while it builds. */
export function follow(key: string) {
  if (key === fx.review) return;
  fx.review = key;
  fx.status = null;
  poll();
}

export async function start(online: boolean) {
  const r = await buildEffects(online);
  if (typeof r === 'string') return showNotice(r);
  fx.status = r;
  poll();
}
