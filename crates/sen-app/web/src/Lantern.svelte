<script lang="ts">
  import { LIT, type Theme } from './themes';

  type Props = { theme: Theme; lit: boolean; current: boolean; quiet: boolean };
  let { theme, lit, current, quiet }: Props = $props();
  const paper = $derived(lit ? LIT.paper : theme.lantern.unlit);
  const rim = $derived(lit ? LIT.rim : theme.lantern.rim);
  const mark = $derived(current ? theme.lantern.current : 'transparent');
</script>

{#if quiet}
  <svg aria-hidden="true" width="40" height="50" viewBox="0 0 48 60">
    <circle cx="24" cy="30" r="8" fill={paper} stroke={rim} stroke-width="2" />
    <path d="M14 54h20" stroke={mark} stroke-width="3" stroke-linecap="round" />
  </svg>
{:else}
  <svg aria-hidden="true" width="40" height="50" viewBox="0 0 48 60">
    <path d="M0 5Q24 13 48 5" fill="none" stroke={theme.lantern.rope} stroke-width="1.5" />
    <path d="M24 9v7" stroke={theme.lantern.rope} stroke-width="1.5" />
    <rect x="17" y="15" width="14" height="4" rx="1" fill="#C9534A" />
    <path d="M15 19h18q5 11 0 22H15q-5-11 0-22z" fill={paper} stroke={rim} stroke-width="1.5" />
    <path d="M13 26h22M13 34h22" stroke={rim} stroke-width="1" opacity=".6" />
    <rect x="17" y="41" width="14" height="4" rx="1" fill="#C9534A" />
    <path d="M14 54h20" stroke={mark} stroke-width="3" stroke-linecap="round" />
  </svg>
{/if}
