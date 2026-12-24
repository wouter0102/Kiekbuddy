<script lang="ts">
  let { name, size = 28 }: { name: 'photos' | 'card' | 'free' | 'drive' | 'help'; size?: number } = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 32 32"
  fill="none"
  stroke="currentColor"
  stroke-width="2"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
  focusable="false"
>
  {#if name === 'photos'}
    <rect x="4" y="9" width="19" height="16" rx="3" />
    <path d="M9 5h15a3 3 0 0 1 3 3v13" />
    <circle cx="10" cy="14" r="1.7" fill="currentColor" stroke="none" />
    <path d="M6 22l5-5 4 4 3-3 4 4" />
  {:else if name === 'card'}
    <path d="M10 4h10l7 7v14a3 3 0 0 1-3 3H9a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3z" />
    <path d="M20 4v5a2 2 0 0 0 2 2h5" />
    <path d="M11 16h1M15 16h1M19 16h1M11 21h1M15 21h1M19 21h1" stroke-width="2.4" />
  {:else if name === 'free'}
    <path d="M5 12a3 3 0 0 1 3-3h4l2.5 3H24a3 3 0 0 1 3 3v8a3 3 0 0 1-3 3H8a3 3 0 0 1-3-3V12z" />
    <path d="M16 22v-8m-3.5 3.5L16 14l3.5 3.5" />
  {:else if name === 'drive'}
    <rect x="4" y="7" width="24" height="18" rx="4" />
    <path d="M4 16h24" />
    <circle cx="11" cy="20.5" r="1" fill="currentColor" stroke="none" />
    <path d="M17 20.5h6" />
  {:else}
    <circle cx="16" cy="16" r="12" />
    <path d="M12.5 12.5a3.5 3.5 0 1 1 5.6 2.8c-1 .8-2.1 1.5-2.1 2.7" />
    <circle cx="16" cy="22.5" r="1" fill="currentColor" stroke="none" />
  {/if}
</svg>
