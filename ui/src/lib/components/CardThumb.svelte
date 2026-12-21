<script lang="ts">
  import { getCardThumb } from '../state/images';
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

  $effect(() => {
    let cancelled = false;
    const vol = volumeId;
    const rel = relPath;
    src = null;
    failed = false;
    getCardThumb(backend, vol, rel)
      .then((url) => {
        if (!cancelled) src = url;
      })
      .catch(() => {
        if (!cancelled) failed = true;
      });
    return () => {
      cancelled = true;
    };
  });
</script>

{#if src}
  <img {src} {alt} draggable="false" />
{:else}
  <div class="ph" role="img" aria-label={alt || (video ? t('library.videoBadge') : t('common.noDate'))}>{failed ? (video ? '▶' : '🖼') : '…'}</div>
{/if}

<style>
  img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .ph { width: 100%; height: 100%; display: grid; place-items: center; background: #e9e5db; color: #8a8478; font-size: 26px; }
</style>
