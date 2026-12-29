<script lang="ts">
  import Icon from './Icon.svelte';
  import { onDestroy, onMount } from 'svelte';
  import type { Backend, LibraryItem, Settings } from '../types';
  import { getPhotoImage, peekPhotoImage } from '../state/images';
  import { formatDate, formatDateTime, formatCoords, hasGps, osmUrl, photoCount, isVideoExt, formatBytes, formatName, isRawExt, isHeicExt } from '../format';
  import { toast, errorMessage } from '../state/toasts.svelte';
  import { t } from '../i18n.svelte';
  import PhotoThumb from './PhotoThumb.svelte';
  import { enterDialog, trapTabKey } from '../a11y';

  let {
    backend,
    items,
    startIndex = 0,
    contextLabel = t('viewer.defaultContext'),
    settings = null,
    onClose,
    onDelete,
  }: {
    backend: Backend;
    items: LibraryItem[];
    startIndex?: number;
    contextLabel?: string;
    settings?: Settings | null;
    onClose: () => void;
    onDelete: (item: LibraryItem) => void;
  } = $props();

  const ZOOM_STEPS = [1, 1.5, 2, 3, 4];

  let index = $state(Math.min(Math.max(startIndex, 0), Math.max(items.length - 1, 0)));
  let infoOpen = $state(false);
  let slideshow = $state(false);
  let fullscreen = $state(false);
  let zoom = $state(1);
  let panX = $state(0);
  let panY = $state(0);
  let previewSrc = $state<string | null>(null);
  let originalSrc = $state<string | null>(null);
  let originalFor = $state<number | null>(null);
  let videoUrl = $state<string | null>(null);
  let videoFor = $state<number | null>(null);
  // Non-reactive handles for the current object URL (revoking inside the load
  // effect must not make the effect depend on the reactive state it writes).
  let lastVideoUrl: string | null = null;
  let loadError = $state<string | null>(null);
  let loadingImage = $state(false);
  let showControls = $state(true);
  let controlsTimer: ReturnType<typeof setTimeout> | null = null;
  let preloadToken = 0;

  // drag-to-pan state
  let dialogEl = $state<HTMLElement | null>(null);
  let restoreFocus: (() => void) | null = null;

  let dragging = $state(false);
  let dragStartX = 0;
  let dragStartY = 0;
  let dragOriginX = 0;
  let dragOriginY = 0;

  // After a delete the list gets shorter: stay on a photo that exists.
  $effect(() => {
    if (index >= items.length && items.length > 0) index = items.length - 1;
  });
  let cur = $derived(items[index]);
  let total = $derived(items.length);
  let position = $derived(index + 1);
  let zoomed = $derived(zoom > 1);
  let intervalMs = $derived(Math.min(10, Math.max(3, settings?.slideshow_seconds ?? 5)) * 1000);
  let loopSlideshow = $derived(settings?.slideshow_loop ?? true);
  let displaySrc = $derived(zoomed && originalSrc && originalFor === cur?.photo.id ? originalSrc : previewSrc);
  let isVideo = $derived(!!cur && isVideoExt(cur.photo.ext));
  let previewStatus = $derived.by(() => {
    if (!cur) return '';
    if (loadError) {
      if (isRawExt(cur.photo.ext)) return t('viewer.rawNoPreview');
      if (isHeicExt(cur.photo.ext)) return t('viewer.heicNoPreview');
      return loadError;
    }
    return loadingImage ? t('common.loading') : t('viewer.previewAvailable');
  });
  // Filmstrips can span up to 2000 photos; only mount a window around the
  // current photo so it does not request hundreds of thumbnails at once.
  let filmstripEntries = $derived.by(() => {
    if (!settings?.viewer_filmstrip || slideshow || total <= 1) return [];
    const radius = 16;
    const start = Math.max(0, index - radius);
    const end = Math.min(total, index + radius + 1);
    return items.slice(start, end).map((it, k) => ({ it, i: start + k }));
  });

  function previewErrorFor(ext: string): string {
    if (isRawExt(ext)) return t('viewer.rawNoPreview');
    if (isHeicExt(ext)) return t('viewer.heicNoPreview');
    return t('viewer.photoError');
  }

  /** Convert an image/video data URL to a Blob without fetch() (works under CSP). */
  function dataUrlToBlob(dataUrl: string): Blob {
    const comma = dataUrl.indexOf(',');
    const meta = comma >= 0 ? dataUrl.slice(0, comma) : '';
    const mime = /^data:([^;,]+)/.exec(meta)?.[1] ?? 'application/octet-stream';
    const b64 = comma >= 0 ? dataUrl.slice(comma + 1) : dataUrl;
    const bin = atob(b64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    return new Blob([bytes], { type: mime });
  }

  async function showInFolder() {
    if (!cur) return;
    try {
      await backend.show_in_folder(cur.photo.id);
    } catch (e) {
      toast(errorMessage(e), 'err');
    }
  }

  async function openExternal() {
    const p = cur?.photo;
    if (!p) return;
    try {
      await backend.open_photo_external(p.id);
    } catch (e) {
      toast(errorMessage(e), 'err');
    }
  }

  // Load the preview whenever the current photo changes; preload neighbours.
  $effect(() => {
    const item = cur;
    const token = ++preloadToken;
    previewSrc = null;
    originalSrc = null;
    originalFor = null;
    loadError = null;
    zoom = 1;
    panX = 0;
    panY = 0;
    if (lastVideoUrl) {
      URL.revokeObjectURL(lastVideoUrl);
      lastVideoUrl = null;
    }
    videoUrl = null;
    videoFor = null;
    if (!item) return;
    // Videos: play the original file in a native <video> player (no preview/zoom).
    if (isVideoExt(item.photo.ext)) {
      if (!item.volume_online) {
        loadError = t('viewer.needDriveVideo', { volume: item.volume_name });
        return;
      }
      if (item.photo.size_bytes > 200 * 1024 * 1024) {
        loadError = t('viewer.videoTooLarge');
        return;
      }
      loadingImage = true;
      getPhotoImage(backend, item.photo.id, 'original')
        .then((dataUrl) => {
          if (token !== preloadToken) return;
          const blob = dataUrlToBlob(dataUrl);
          const url = URL.createObjectURL(blob);
          lastVideoUrl = url;
          videoUrl = url;
          videoFor = item.photo.id;
          loadingImage = false;
        })
        .catch(() => {
          if (token !== preloadToken) return;
          loadError = t('viewer.videoError');
          loadingImage = false;
        });
      return;
    }
    if (!item.volume_online && !item.preview_cached) {
      loadError = t('viewer.needDrivePhoto', { volume: item.volume_name });
      return;
    }
    loadingImage = true;
    // When no larger preview is cached yet, show the already-loaded thumbnail
    // immediately (if any) while the preview is generated in the background.
    // `peekPhotoImage` never starts an extra decode for an unseen photo.
    if (!item.preview_cached) {
      const cachedThumb = peekPhotoImage(item.photo.id, 'thumb');
      if (cachedThumb) {
        cachedThumb
          .then((url) => {
            if (token !== preloadToken || previewSrc) return;
            previewSrc = url;
          })
          .catch(() => {});
      } else {
        backend
          .quick_thumb({ photoId: item.photo.id })
          .then((quick) => {
            if (quick && token === preloadToken && !previewSrc) previewSrc = quick.data_url;
          })
          .catch(() => {});
      }
    }
    getPhotoImage(backend, item.photo.id, 'preview')
      .then((url) => {
        if (token !== preloadToken) return;
        previewSrc = url;
        loadingImage = false;
      })
      .catch(async () => {
        if (token !== preloadToken) return;
        // No preview cached: try the original when the drive is online and the
        // browser can display the format (RAW/HEIC originals cannot be decoded).
        if (item.volume_online && !isRawExt(item.photo.ext) && !isHeicExt(item.photo.ext)) {
          try {
            const url = await getPhotoImage(backend, item.photo.id, 'original');
            if (token !== preloadToken) return;
            previewSrc = url;
            loadingImage = false;
            return;
          } catch {
            /* fall through */
          }
        }
        if (token !== preloadToken) return;
        loadError = item.volume_online
          ? previewErrorFor(item.photo.ext)
          : t('viewer.needDrivePhoto', { volume: item.volume_name });
        loadingImage = false;
      });
    // Warm the cache for the neighbours (fire and forget).
    for (const ni of [index - 1, index + 1]) {
      const n = items[ni];
      if (n && !isVideoExt(n.photo.ext) && (n.volume_online || n.preview_cached)) {
        getPhotoImage(backend, n.photo.id, 'preview').catch(() => {});
      }
    }
  });

  // When zoomed in, fetch the original file for sharp detail.
  $effect(() => {
    const item = cur;
    if (zoomed && item && originalFor !== item.photo.id) {
      const id = item.photo.id;
      getPhotoImage(backend, id, 'original')
        .then((url) => {
          if (cur?.photo.id === id) {
            originalSrc = url;
            originalFor = id;
          }
        })
        .catch(() => {
          if (cur?.photo.id === id) toast(t('viewer.originalError'), 'warn');
        });
    }
  });

  // Slideshow timer.
  $effect(() => {
    if (!slideshow) return;
    const ms = intervalMs;
    const timer = setInterval(() => advanceSlideshow(), ms);
    return () => clearInterval(timer);
  });

  // Reveal controls on mouse movement during the slideshow, then fade them out.
  function wakeControls() {
    if (!slideshow) return;
    // Keep controls visible during slideshow for accessibility.
    showControls = true;
  }

  function stopSlideshow() {
    slideshow = false;
    showControls = true;
    if (controlsTimer) {
      clearTimeout(controlsTimer);
      controlsTimer = null;
    }
  }

  function toggleSlideshow() {
    if (slideshow) {
      stopSlideshow();
      return;
    }
    infoOpen = false;
    zoomReset();
    slideshow = true;
    wakeControls();
  }

  function advanceSlideshow() {
    if (index + 1 < total) {
      goTo(index + 1);
    } else if (loopSlideshow && total > 0) {
      goTo(0);
    } else {
      stopSlideshow();
      toast(t('viewer.slideshowDone'), 'info', 3000);
    }
  }

  function goTo(newIndex: number) {
    if (newIndex < 0 || newIndex >= total || newIndex === index) return;
    index = newIndex;
  }

  function next() {
    goTo(index + 1);
  }
  function prev() {
    goTo(index - 1);
  }

  function zoomIn() {
    if (isVideo) return;
    const nextStep = ZOOM_STEPS.find((z) => z > zoom + 1e-9) ?? ZOOM_STEPS[ZOOM_STEPS.length - 1];
    zoom = nextStep;
  }
  function zoomOut() {
    if (isVideo) return;
    const prevSteps = ZOOM_STEPS.filter((z) => z < zoom - 1e-9);
    zoom = prevSteps.length ? prevSteps[prevSteps.length - 1] : 1;
    if (zoom === 1) {
      panX = 0;
      panY = 0;
    }
  }
  function zoomReset() {
    zoom = 1;
    panX = 0;
    panY = 0;
  }
  function toggleZoomClick() {
    if (isVideo) return;
    if (zoomed) zoomReset();
    else zoom = 2;
  }

  function onPointerDown(e: PointerEvent) {
    if (!zoomed) return;
    dragging = true;
    dragStartX = e.clientX;
    dragStartY = e.clientY;
    dragOriginX = panX;
    dragOriginY = panY;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function onPointerMove(e: PointerEvent) {
    if (!dragging) return;
    panX = dragOriginX + (e.clientX - dragStartX);
    panY = dragOriginY + (e.clientY - dragStartY);
  }
  function onPointerUp(e: PointerEvent) {
    dragging = false;
    try {
      (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
  }

  async function toggleFullscreen() {
    try {
      if (!document.fullscreenElement) {
        await document.documentElement.requestFullscreen();
      } else {
        await document.exitFullscreen();
      }
    } catch {
      toast(t('viewer.fullscreenError'), 'warn');
    }
  }

  function onFullscreenChange() {
    fullscreen = !!document.fullscreenElement;
  }

  function close() {
    stopSlideshow();
    if (document.fullscreenElement) {
      document.exitFullscreen().catch(() => {});
    }
    onClose();
  }

  function toggleInfo() {
    infoOpen = !infoOpen;
  }

  async function openMap() {
    const p = cur?.photo;
    if (!p || !hasGps(p)) return;
    try {
      await backend.open_external(osmUrl(p.gps_lat!, p.gps_lon!));
    } catch (e) {
      toast(errorMessage(e), 'err');
    }
  }

  function onKey(e: KeyboardEvent) {
    const el = e.target as HTMLElement | null;
    // The delete question and its result have their own keys.
    if (el?.closest('.delete-back, .undo-bar')) return;
    if (el && ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName)) return;
    if (e.key === 'Tab') {
      trapTabKey(e, dialogEl);
      return;
    }
    const control = el?.closest('button, a, summary, video');
    if (control && (e.key === ' ' || e.key === 'Spacebar' || e.key === 'Enter')) return;
    switch (e.key) {
      case 'ArrowRight':
        e.preventDefault();
        if (slideshow) wakeControls();
        next();
        break;
      case 'ArrowLeft':
        e.preventDefault();
        if (slideshow) wakeControls();
        prev();
        break;
      case 'Escape':
        e.preventDefault();
        if (slideshow) stopSlideshow();
        else if (infoOpen) infoOpen = false;
        else close();
        break;
      case ' ':
      case 'Spacebar':
        e.preventDefault();
        toggleSlideshow();
        break;
      case 'f':
      case 'F':
        e.preventDefault();
        toggleFullscreen();
        break;
      case 'i':
      case 'I':
        e.preventDefault();
        toggleInfo();
        break;
      case '+':
      case '=':
        e.preventDefault();
        zoomIn();
        break;
      case '-':
      case '_':
        e.preventDefault();
        zoomOut();
        break;
      case '0':
        e.preventDefault();
        zoomReset();
        break;
    }
  }

  onMount(() => {
    restoreFocus = enterDialog(dialogEl);
  });

  onDestroy(() => {
    if (controlsTimer) clearTimeout(controlsTimer);
    if (lastVideoUrl) URL.revokeObjectURL(lastVideoUrl);
    if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
    restoreFocus?.();
  });
</script>

<svelte:window
  onkeydown={onKey}
  onfullscreenchange={onFullscreenChange}
  onmousemove={wakeControls}
  ontouchstart={wakeControls}
/>

<div
  class="viewer"
  bind:this={dialogEl}
  tabindex="-1"
  class:slideshow={slideshow}
  class:show-controls={showControls}
  class:hide-cursor={false}
  role="dialog"
  aria-modal="true"
  aria-label={t('viewer.aria', { context: contextLabel })}
>
  <div class="viewer-top">
    <div class="context grow"><strong>{contextLabel}</strong> · {photoCount(total)}</div>
    <div class="row gap-sm wrap" style="justify-content:flex-end">
      {#if !slideshow && !isVideo}
        <button class="vbtn round" onclick={zoomOut} disabled={zoom <= 1} aria-label={t('viewer.zoomOut')} title={t('viewer.zoomOut')}><Icon name="minus" /></button>
        <span class="viewer-zoom" aria-live="polite">{Math.round(zoom * 100)}%</span>
        <button class="vbtn round" onclick={zoomIn} disabled={zoom >= ZOOM_STEPS[ZOOM_STEPS.length - 1]} aria-label={t('viewer.zoomIn')} title={t('viewer.zoomIn')}><Icon name="plus" /></button>
        {#if zoomed}
          <button class="vbtn" onclick={zoomReset} title={t('viewer.fitTitle')}>{t('viewer.fit')}</button>
        {/if}
      {/if}
      {#if !slideshow && cur?.volume_online}
        <button class="vbtn" onclick={() => onDelete(cur)}><Icon name="trash" /> {t('viewer.delete')}</button>
      {/if}
      <button class="vbtn" class:on={infoOpen && !slideshow} onclick={toggleInfo} aria-pressed={infoOpen}><Icon name="info" /> {t('viewer.info')}</button>
      {#if !slideshow}
        <button class="vbtn" class:on={slideshow} onclick={toggleSlideshow} aria-pressed={slideshow} title={t('viewer.slideshowTitle')}>
          <Icon name="play" /> {t('viewer.slideshow')}
        </button>
      {/if}
      <button class="vbtn" onclick={toggleFullscreen} class:on={fullscreen} title={t('viewer.fullscreenTitle')}>
        <Icon name={fullscreen ? 'small' : 'big'} /> {fullscreen ? t('viewer.small') : t('viewer.big')}
      </button>
      <button class="vbtn round viewer-close" onclick={close} aria-label={t('common.close')} title={t('viewer.closeTitle')}><Icon name="close" /></button>
    </div>
  </div>

  <div class="viewer-stage">
    <button class="viewer-nav prev" onclick={prev} disabled={index === 0} aria-label={t('viewer.prevAria')} title={t('viewer.prevTitle')}><Icon name="left" size={34} /></button>

    {#if cur && !cur.volume_online && !isVideo}
      <div class="viewer-badge" role="status">
        <span><Icon name="warning" /> {t('viewer.offlineBadge', { volume: cur.volume_name })}</span>
      </div>
    {/if}

    <div class="viewer-image-wrap" class:zoomed>
      {#if loadError}
        <div class="viewer-message">
          <div style="font-size:46px" aria-hidden="true"><Icon name={isVideo ? 'video' : 'camera'} /></div>
          <p>{loadError}</p>
          {#if cur && cur.volume_online}
            <button class="vbtn" onclick={openExternal}>{t('viewer.openExternal')}</button>
          {/if}
        </div>
      {:else if isVideo && cur}
        {#if videoUrl && videoFor === cur.photo.id}
          <video
            class="viewer-video"
            src={videoUrl}
            controls={!slideshow}
            playsinline
            preload="metadata"
            aria-label={t('viewer.videoAria', { date: cur.photo.taken_local ? formatDate(cur.photo.taken_local) : t('viewer.unknownDateLower') })}
            onerror={() => {
              if (cur && isVideo && videoFor === cur.photo.id) {
                loadError = t('viewer.videoPlayError');
                loadingImage = false;
              }
            }}
          ></video>
        {:else}
          <div class="viewer-message">
            <span class="spinner" style="width: 34px; height: 34px; border-color: rgba(255, 255, 255, 0.25); border-top-color: #f6f3ec"></span>
            <p>{t('viewer.videoLoading')}</p>
          </div>
        {/if}
      {:else if displaySrc && cur}
        <img
          src={displaySrc}
          alt={t('viewer.photoAlt', { date: cur.photo.taken_local ? formatDate(cur.photo.taken_local) : t('viewer.unknownDateLower') })}
          draggable="false"
          style:transform={zoomed ? `translate(${panX}px, ${panY}px) scale(${zoom})` : undefined}
          ondblclick={toggleZoomClick}
          onpointerdown={onPointerDown}
          onpointermove={onPointerMove}
          onpointerup={onPointerUp}
          onpointercancel={onPointerUp}
          onerror={() => {
            if (cur) {
              loadError = previewErrorFor(cur.photo.ext);
              loadingImage = false;
            }
          }}
        />
      {:else}
        <div class="viewer-message">
          <span class="spinner" style="width:34px;height:34px;border-color:rgba(255,255,255,0.25);border-top-color:#f6f3ec"></span>
          <p>{t('viewer.photoLoading')}</p>
        </div>
      {/if}
    </div>

    <button class="viewer-nav next" onclick={next} disabled={index === total - 1} aria-label={t('viewer.nextAria')} title={t('viewer.nextTitle')}><Icon name="right" size={34} /></button>

    {#if slideshow}
      <button class="vbtn viewer-back-big" onclick={stopSlideshow}><Icon name="stop" /> {t('viewer.stop')}</button>
    {/if}

    {#if settings?.viewer_filmstrip && !slideshow && total > 1}
      <div class="filmstrip" role="group" aria-label={t('viewer.filmstripAria')}>
        {#each filmstripEntries as { it, i } (it.photo.id)}
          <button class="film-thumb" class:active={i === index} onclick={() => goTo(i)} aria-label={t('viewer.goToPhoto', { n: i + 1 })}>
            <PhotoThumb {backend} photoId={it.photo.id} tier="thumb" alt="" ext={it.photo.ext} />
          </button>
        {/each}
      </div>
    {/if}

    {#if infoOpen && cur && !slideshow}
      <aside class="viewer-info" aria-label={t('viewer.infoAria')}>
        <h3>{t('viewer.about')}</h3>
        <div class="info-row">
          <span class="k">{t('viewer.file')}</span>
          <span class="v">
            <div class="info-filename">{cur.photo.filename}</div>
            <div class="path">{cur.photo.rel_path}</div>
            {#if cur.volume_online}
              <button class="vbtn" style="margin-top: 8px" onclick={showInFolder}><Icon name="folder" /> {t('viewer.showInFolder')}</button>
            {/if}
          </span>
        </div>
        <div class="info-row">
          <span class="k">{t('viewer.format')}</span>
          <span class="v">{formatName(cur.photo.ext)}</span>
        </div>
        <div class="info-row">
          <span class="k">{t('viewer.size')}</span>
          <span class="v">{formatBytes(cur.photo.size_bytes)}</span>
        </div>
        <div class="info-row">
          <span class="k">{t('viewer.preview')}</span>
          <span class="v">{previewStatus}</span>
        </div>
        <div class="info-row">
          <span class="k">{t('viewer.date')}</span>
          <span class="v">{cur.photo.taken_local ? formatDateTime(cur.photo.taken_local) : t('common.unknownDate')}</span>
        </div>
        <div class="info-row">
          <span class="k">{t('viewer.drive')}</span>
          <span class="v">
            {cur.volume_name}
            {#if cur.volume_online}
              <span class="badge success" style="margin-left:6px">{t('common.connectedLower')}</span>
            {:else}
              <span class="badge warn" style="margin-left:6px">{t('common.notConnectedLower')}</span>
            {/if}
          </span>
        </div>
        <div class="info-row">
          <span class="k">{t('viewer.location')}</span>
          <span class="v">
            {#if hasGps(cur.photo)}
              <div><Icon name="place" /> {formatCoords(cur.photo.gps_lat!, cur.photo.gps_lon!)}</div>
              <button class="vbtn" onclick={openMap}>{t('viewer.openMap')}</button>
            {:else}
              <span style="color:var(--viewer-muted)">{t('viewer.noLocation')}</span>
            {/if}
          </span>
        </div>
      </aside>
    {/if}
  </div>

  <div class="viewer-bottom">
    <div class="viewer-counter" aria-live="polite">{t('viewer.counter', { pos: position, total })}</div>
  </div>
</div>

<style>
  .viewer-close { margin-left: 4px; font-size: 28px; line-height: 1; padding-bottom: 3px; }
  .info-filename { font-weight: 600; overflow-wrap: anywhere; }
  .viewer-message { display: flex; flex-direction: column; align-items: center; gap: 14px; color: var(--viewer-ink); text-align: center; padding: 24px; max-width: 520px; }
  .viewer-message p { font-size: 20px; margin: 0; }
  .viewer-image-wrap img { transition: transform 120ms ease; }
  .viewer-video { max-width: 100%; max-height: 100%; width: auto; height: auto; border-radius: 8px; background: #000; box-shadow: 0 10px 50px rgba(0, 0, 0, 0.5); }
  .viewer-image-wrap.zoomed img { transition: none; }
  .filmstrip { position: absolute; left: 50%; bottom: 8px; transform: translateX(-50%); z-index: 4; display: flex; gap: 6px; max-width: 72%; overflow-x: auto; padding: 6px 8px; background: rgba(19,23,26,0.72); border-radius: 12px; }
  .film-thumb { flex: 0 0 auto; width: 62px; height: 46px; border-radius: 8px; overflow: hidden; padding: 0; border: 2px solid transparent; background: #222; cursor: pointer; opacity: 0.65; }
  .film-thumb.active { border-color: #f6f3ec; opacity: 1; }
  .vbtn[disabled] { opacity: 0.35; cursor: default; pointer-events: none; }
  .viewer-nav[disabled] { opacity: 0.25; cursor: default; }
  @media (max-width: 760px) {
    .viewer-top { flex-wrap: wrap; }
  }
</style>
