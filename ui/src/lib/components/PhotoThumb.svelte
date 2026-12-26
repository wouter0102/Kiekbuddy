<script lang="ts">
  import Icon from './Icon.svelte';
  import { onMount } from 'svelte';
  import { getPhotoImage } from '../state/images';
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
  // Only fetch when the tile is near the viewport; a library page can hold
  // hundreds of tiles and generating every thumbnail up front would make the
  // whole grid (and the viewer) feel slow.
  let visible = $state(false);

  onMount(() => {
    if (!('IntersectionObserver' in window)) {
      visible = true;
      return;
    }
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          visible = true;
          io.disconnect();
        }
      },
      { rootMargin: '400px 0px' },
    );
    io.observe(host);
    return () => io.disconnect();
  });

  $effect(() => {
    if (!visible) return;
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
