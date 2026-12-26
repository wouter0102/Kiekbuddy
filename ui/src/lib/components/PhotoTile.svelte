<script lang="ts">
  import Icon from './Icon.svelte';
  import type { Backend, LibraryItem } from '../types';
  import PhotoThumb from './PhotoThumb.svelte';
  import { formatDate, hasGps, isVideoExt } from '../format';
  import { t } from '../i18n.svelte';

  let {
    backend,
    item,
    onopen,
  }: { backend: Backend; item: LibraryItem; onopen: () => void } = $props();
</script>

<button
  class="photo-tile"
  onclick={onopen}
  aria-label={t('library.tileOpenAria', {
    filename: item.photo.filename,
    date: item.photo.taken_local ? `, ${formatDate(item.photo.taken_local)}` : '',
  })}
>
  <div class="photo-thumb">
    <PhotoThumb {backend} photoId={item.photo.id} tier="thumb" alt={item.photo.filename} ext={item.photo.ext} />
    {#if isVideoExt(item.photo.ext)}
      <span class="video-badge" aria-hidden="true"><Icon name="play" /> {t('library.videoBadge')}</span>
    {/if}
    {#if !item.volume_online}
      <span class="badge offline">{t('library.onDrive', { name: item.volume_name })}</span>
    {:else if item.photo.taken_year == null}
      <span class="badge neutral">{t('common.noDate')}</span>
    {/if}
    {#if hasGps(item.photo)}
      <span class="gps-dot" title={t('library.gpsTitle')}><Icon name="place" /></span>
    {/if}
  </div>
  <div class="photo-meta">
    <span class="date">{item.photo.taken_local ? formatDate(item.photo.taken_local) : t('common.unknownDate')}</span>
    <span class="sub">{item.album_names.length ? item.album_names.join(', ') : item.volume_name}</span>
  </div>
</button>

<style>
  .video-badge { position: absolute; left: 8px; top: 8px; background: rgba(19, 23, 26, 0.72); color: #fff; border-radius: 999px; padding: 3px 10px; font-size: 13px; font-weight: 600; }
</style>
