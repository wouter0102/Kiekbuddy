<script lang="ts">
  import Icon from './Icon.svelte';
  import { getPhotoImage, watchThumb } from '../state/images';
  import type { Backend } from '../types';
  import { t } from '../i18n.svelte';
  import { formatName, isRawExt } from '../format';

  let {
    backend,
    photoId,
    tier = 'thumb',
    alt = '',
    ext = '',
  }: { backend: Backend; photoId: number; tier?: 'thumb' | 'preview' | 'original'; alt?: string; ext?: string } = $props();

  let src = $state<string | null>(null);
  let failed = $state(false);
  let host: HTMLDivElement;

  $effect(() => {
    src = null;
    failed = false;
    if (tier === 'thumb') {
      return watchThumb(host, backend, { photoId }, (url) => (src = url), () => (failed = true));
    }
    let cancelled = false;
    getPhotoImage(backend, photoId, tier)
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

  let failedLabel = $derived(ext ? (isRawExt(ext) ? 'RAW' : formatName(ext)) : '');
</script>

<div class="thumb" bind:this={host}>
  {#if src}
    <img {src} {alt} draggable="false" />
  {:else if failed}
    <div class="ph failed" role="img" aria-label={alt || failedLabel || t('library.title')}>{#if failedLabel}{failedLabel}{:else}<Icon name="photos" size={30} />{/if}</div>
  {:else}
    <div class="ph" role="img" aria-label={alt || t('common.loading')}>…</div>
  {/if}
</div>

<style>
  .thumb { width: 100%; height: 100%; }
  img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .ph { width: 100%; height: 100%; display: grid; place-items: center; background: #e9e5db; color: var(--muted, #5a6670); font-size: 30px; }
  .ph.failed { font-size: 14px; font-weight: 700; letter-spacing: 0.04em; padding: 4px; text-align: center; }
</style>
