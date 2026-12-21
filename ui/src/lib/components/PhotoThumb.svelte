<script lang="ts">
  import { getPhotoImage } from '../state/images';
  import type { Backend } from '../types';
  import { t } from '../i18n.svelte';

  let {
    backend,
    photoId,
    tier = 'thumb',
    alt = '',
  }: { backend: Backend; photoId: number; tier?: 'thumb' | 'preview' | 'original'; alt?: string } = $props();

  let src = $state<string | null>(null);
  let failed = $state(false);

  $effect(() => {
    let cancelled = false;
    const id = photoId;
    src = null;
    failed = false;
    getPhotoImage(backend, id, tier)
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
  <img {src} {alt} loading="lazy" draggable="false" />
{:else}
  <div class="ph" role="img" aria-label={alt || t('library.tileOpenAria', { filename: '', date: '' })}>{failed ? '🖼' : '…'}</div>
{/if}

<style>
  img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .ph { width: 100%; height: 100%; display: grid; place-items: center; background: #e9e5db; color: #8a8478; font-size: 30px; }
</style>
