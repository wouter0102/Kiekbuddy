<script lang="ts">
  import Icon from './Icon.svelte';
  import { watchThumb } from '../state/images';
  import type { Backend } from '../types';
  import { t } from '../i18n.svelte';

  let {
    backend,
    volumeId,
    relPath,
    alt = '',
    video = false,
  }: { backend: Backend; volumeId: string; relPath: string; alt?: string; video?: boolean } = $props();

  let src = $state<string | null>(null);
  let failed = $state(false);
  let host: HTMLDivElement;

  $effect(() => {
    src = null;
    failed = false;
    return watchThumb(host, backend, { volumeId, relPath }, (url) => (src = url), () => (failed = true));
  });
</script>

<div class="thumb" bind:this={host}>
  {#if src}
    <img {src} {alt} draggable="false" />
  {:else}
    <div class="ph" role="img" aria-label={alt || (failed ? (video ? t('library.videoBadge') : t('common.loading')) : t('common.loading'))}>{#if failed}<Icon name={video ? 'play' : 'photos'} size={30} />{:else}…{/if}</div>
  {/if}
</div>

<style>
  .thumb { width: 100%; height: 100%; }
  img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .ph { width: 100%; height: 100%; display: grid; place-items: center; background: #e9e5db; color: var(--muted, #5a6670); font-size: 26px; }
</style>
