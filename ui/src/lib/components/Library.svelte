<script lang="ts">
  import type { Album, Backend, LibraryItem, LibraryOverview, PhotoFilter } from '../types';
  import PhotoThumb from './PhotoThumb.svelte';
  import { formatDate, formatMonth, formatMonthShort, hasGps, photoCount, isVideoExt } from '../format';
  import { toast, errorMessage } from '../state/toasts.svelte';
  import { t } from '../i18n.svelte';

  let {
    backend,
    overview,
    albums,
    onOpenViewer,
    onOpenWizard,
    onRefresh,
  }: {
    backend: Backend;
    overview: LibraryOverview | null;
    albums: Album[];
    onOpenViewer: (photoId: number, filter: PhotoFilter, contextLabel: string) => void;
    /** `null` = let the wizard ask which connected drive/card to use. */
    onOpenWizard: (volumeId: string | null) => void;
    onRefresh: () => Promise<void> | void;
  } = $props();

  let search = $state('');
  let albumId = $state<number | null>(null);
  let year = $state<number | null>(null);
  let month = $state<number | null>(null);
  let unknownDate = $state(false);
  let volumeId = $state<string | null>(null);
  let items = $state<LibraryItem[]>([]);
  let loading = $state(true);
  let loadingMore = $state(false);
  let hasMore = $state(false);
  let loadError = $state<string | null>(null);
  let reqToken = 0;
  let gridEl = $state<HTMLElement | null>(null);
  let sentinel = $state<HTMLElement | null>(null);
  const PAGE = 200;
  const MONTHS = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
  let lastFilterKey = '';

  // Inline date picker (calm month/year jump instead of scrolling for years).
  let datePickerOpen = $state(false);
  let pickerYear = $state<number | null>(null);

  // "Niet nu" on the card strip hides it for this card until it is reinserted.
  let dismissedCard = $state<string | null>(null);

  let showNewAlbum = $state(false);
  let newAlbumName = $state('');
  let similarAlbum = $state<Album | null>(null);
  let creatingAlbum = $state(false);
  let creatingError = $state<string | null>(null);

  let cardVol = $derived(overview?.volumes.find((v) => v.looks_like_card && v.online) ?? null);
  let showCardStrip = $derived(!!cardVol && dismissedCard !== cardVol.volume.id);

  function buildFilter(): PhotoFilter {
    return {
      search: search.trim() || null,
      album_id: albumId,
      year: unknownDate ? null : year,
      month: unknownDate || year == null ? null : month,
      unknown_date: unknownDate,
      volume_id: volumeId,
    };
  }

  // Reload the first page whenever a filter changes (small debounce for
  // typing). Further pages load automatically as the user scrolls.
  $effect(() => {
    const f = buildFilter();
    const key = JSON.stringify(f);
    if (key === lastFilterKey) return;
    lastFilterKey = key;
    const token = ++reqToken;
    loading = true;
    loadingMore = false;
    hasMore = false;
    loadError = null;
    const t = setTimeout(() => {
      backend
        .library({ ...f, limit: PAGE, offset: 0 })
        .then((res) => {
          if (token !== reqToken) return;
          items = res;
          hasMore = res.length >= PAGE;
          loading = false;
        })
        .catch((e) => {
          if (token !== reqToken) return;
          loadError = errorMessage(e);
          loading = false;
        });
    }, 160);
    return () => clearTimeout(t);
  });

  async function loadMore() {
    if (loading || loadingMore || !hasMore) return;
    const token = reqToken;
    const f = buildFilter();
    loadingMore = true;
    try {
      const res = await backend.library({ ...f, limit: PAGE, offset: items.length });
      if (token !== reqToken) return;
      const seen = new Set(items.map((x) => x.photo.id));
      const fresh = res.filter((x) => !seen.has(x.photo.id));
      if (fresh.length) items = [...items, ...fresh];
      hasMore = res.length >= PAGE && fresh.length > 0;
    } catch (e) {
      if (token === reqToken) toast(errorMessage(e), 'err');
    } finally {
      if (token === reqToken) loadingMore = false;
    }
  }

  // Infinite scroll: observe a sentinel near the bottom and fetch the next page.
  $effect(() => {
    const el = sentinel;
    if (!el || !hasMore || loading || loadingMore) return;
    const loadedCount = items.length;
    if (loadedCount === 0) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) loadMore();
      },
      { rootMargin: '600px 0px' },
    );
    io.observe(el);
    return () => io.disconnect();
  });

  let dateButtonLabel = $derived.by(() => {
    if (year != null && month != null) {
      const txt = formatMonth(year, month);
      return `${txt.charAt(0).toUpperCase()}${txt.slice(1)}`;
    }
    if (year != null) return String(year);
    return t('library.findByDate');
  });

  let pickerMonths = $derived.by(() => {
    const map = new Map<number, number>();
    if (pickerYear != null) {
      for (const [y, m, count] of overview?.months ?? []) {
        if (y === pickerYear) map.set(m, count);
      }
    }
    return map;
  });

  function toggleDatePicker() {
    datePickerOpen = !datePickerOpen;
    if (datePickerOpen) {
      pickerYear = year ?? overview?.years?.[0]?.[0] ?? null;
    }
  }

  function choosePickerYear(value: string) {
    const y = value ? Number(value) : null;
    pickerYear = y;
    if (y == null) {
      year = null;
      month = null;
    } else {
      unknownDate = false;
      year = y;
      month = null;
    }
  }

  function chooseMonth(m: number) {
    if (pickerYear == null) return;
    unknownDate = false;
    year = pickerYear;
    month = m;
    datePickerOpen = false;
  }

  function clearDateFilter() {
    year = null;
    month = null;
    unknownDate = false;
    pickerYear = null;
    datePickerOpen = false;
  }

  // Date headers: photos are ordered by capture date (newest first, unknown last)
  // and grouped per month, like flipping through a photo album by date.
  interface DateGroup {
    key: string;
    label: string;
    entries: { item: LibraryItem; index: number }[];
  }
  let groups = $derived.by<DateGroup[]>(() => {
    const map = new Map<string, DateGroup>();
    items.forEach((item, index) => {
      const y = item.photo.taken_year;
      const m = item.photo.taken_month;
      const key = y != null && m != null ? `${y}-${String(m).padStart(2, '0')}` : 'unknown';
      let g = map.get(key);
      if (!g) {
        let label = t('common.unknownDate');
        if (y != null && m != null) {
          const txt = formatMonth(y, m);
          label = txt.charAt(0).toUpperCase() + txt.slice(1);
        }
        g = { key, label, entries: [] };
        map.set(key, g);
      }
      g.entries.push({ item, index });
    });
    return [...map.values()];
  });

  let contextLabel = $derived.by(() => {
    if (albumId != null) {
      const a = albums.find((x) => x.id === albumId);
      return a ? t('library.contextMap', { name: a.name }) : t('library.contextMapFallback');
    }
    if (unknownDate) return t('common.unknownDate');
    if (volumeId) {
      const v = overview?.volumes.find((x) => x.volume.id === volumeId);
      return t('library.contextDrive', { name: v ? v.volume.worker_name ?? v.volume.label : volumeId });
    }
    if (year != null && month != null) {
      const txt = formatMonth(year, month);
      return t('library.contextMonth', { date: `${txt.charAt(0).toUpperCase()}${txt.slice(1)}` });
    }
    if (year != null) return t('library.contextYear', { year });
    return t('library.title');
  });

  let activeFilterCount = $derived(
    (albumId != null ? 1 : 0) + (year != null || month != null ? 1 : 0) + (unknownDate ? 1 : 0) + (volumeId ? 1 : 0) + (search.trim() ? 1 : 0)
  );

  function clearFilters() {
    albumId = null;
    year = null;
    month = null;
    unknownDate = false;
    volumeId = null;
    search = '';
    datePickerOpen = false;
    pickerYear = null;
  }

  async function checkSimilar() {
    const name = newAlbumName.trim();
    if (!name) {
      similarAlbum = null;
      return;
    }
    try {
      const s = await backend.find_similar_album(name);
      similarAlbum = s && s.name.toLowerCase() !== name.toLowerCase() ? s : null;
    } catch {
      similarAlbum = null;
    }
  }

  async function createAlbum(useSimilar: boolean) {
    creatingError = null;
    const name = newAlbumName.trim();
    if (useSimilar && similarAlbum) {
      albumId = similarAlbum.id;
      showNewAlbum = false;
      newAlbumName = '';
      similarAlbum = null;
      return;
    }
    if (!name) {
      creatingError = t('library.typeNameFirst');
      return;
    }
    creatingAlbum = true;
    try {
      const a = await backend.create_album(name, 'client');
      await onRefresh();
      albumId = a.id;
      showNewAlbum = false;
      newAlbumName = '';
      similarAlbum = null;
      toast(t('library.mapCreated', { name: a.name }), 'success');
    } catch (e) {
      creatingError = errorMessage(e);
    } finally {
      creatingAlbum = false;
    }
  }

  function openItem(index: number) {
    const item = items[index];
    if (item) onOpenViewer(item.photo.id, buildFilter(), contextLabel);
  }
</script>

{#if overview}
  {#if cardVol && showCardStrip}
    <div class="card-strip" role="status">
      <span aria-hidden="true" class="strip-icon">💳</span>
      <strong class="grow">{t('library.cardIn', { name: cardVol.volume.worker_name ?? cardVol.volume.label })}</strong>
      <button class="btn btn-primary" onclick={() => onOpenWizard(cardVol!.volume.id)}>{t('library.cardSave')}</button>
      <button class="btn btn-ghost" onclick={() => (dismissedCard = cardVol!.volume.id)}>{t('common.notNow')}</button>
    </div>
  {/if}

  <section bind:this={gridEl} class="stack" aria-label={t('library.sectionAria')}>
    <div class="row between wrap">
      <div class="row" style="align-items: baseline">
        <h1 style="margin: 0">{t('library.title')}</h1>
        {#if !loading && !loadError}<span class="muted">{photoCount(items.length)}{hasMore ? '+' : ''}</span>{/if}
      </div>
      {#if activeFilterCount > 0}
        <button class="btn btn-ghost btn-sm" onclick={clearFilters}>{t('library.clear', { n: activeFilterCount })}</button>
      {/if}
    </div>

    <div class="filters">
      <input class="input search-box" type="search" placeholder={t('library.searchPlaceholder')} aria-label={t('library.searchAria')} bind:value={search} />
      <button class="chip" class:active={albumId === null && !unknownDate && year === null && month === null && volumeId === null} onclick={() => { albumId = null; year = null; month = null; unknownDate = false; volumeId = null; datePickerOpen = false; }}>{t('library.filterAll')}</button>
      <button class="chip date-jump" class:active={!unknownDate && (year !== null || month !== null)} aria-expanded={datePickerOpen} onclick={toggleDatePicker}>
        📅 {dateButtonLabel}
      </button>
      <button class="chip" class:active={unknownDate} onclick={() => { unknownDate = !unknownDate; year = null; month = null; datePickerOpen = false; }}>{t('common.unknownDate')} <span class="count">{overview.unknown_date_count}</span></button>
      <select class="select" style="width:auto; min-width:160px" aria-label={t('library.filterDriveAria')} bind:value={volumeId}>
        <option value={null}>{t('library.allDrives')}</option>
        {#each overview.volumes.filter((v) => !v.looks_like_card) as v (v.volume.id)}
          <option value={v.volume.id}>{v.volume.worker_name ?? v.volume.label}{v.online ? '' : t('library.offlineSuffix')}</option>
        {/each}
      </select>
    </div>

    {#if datePickerOpen}
      <div class="card card-flat date-panel" role="group" aria-label={t('library.datePickerAria')}>
        <div class="row between wrap" style="align-items: center; gap: 10px">
          <strong>📅 {t('library.findByDate')}</strong>
          <button class="btn btn-ghost btn-sm" onclick={() => (datePickerOpen = false)} aria-label={t('common.close')}>×</button>
        </div>
        <div class="date-controls">
          <label class="field date-year">
            <span class="small muted">{t('library.year')}</span>
            <select class="select" aria-label={t('library.dateYearAria')} value={pickerYear ?? ''} onchange={(e) => choosePickerYear(e.currentTarget.value)}>
              <option value="">{t('library.chooseYear')}</option>
              {#each overview.years as [y, count] (y)}
                <option value={y}>{y} ({count})</option>
              {/each}
            </select>
          </label>
          {#if pickerYear != null}
            <div class="month-grid" role="group" aria-label={t('library.dateMonthAria')}>
              {#each MONTHS as m}
                {@const count = pickerMonths.get(m) ?? 0}
                <button
                  class="chip month-chip"
                  class:active={year === pickerYear && month === m}
                  disabled={count === 0}
                  onclick={() => chooseMonth(m)}
                  aria-label={`${formatMonth(pickerYear, m)} (${count})`}
                  title={formatMonth(pickerYear, m)}
                >
                  {formatMonthShort(m)} <span class="count">{count}</span>
                </button>
              {/each}
            </div>
          {/if}
        </div>
        <div class="row gap-sm wrap" style="margin-top: 12px">
          {#if year != null || month != null}
            <button class="btn btn-ghost btn-sm" onclick={clearDateFilter}>{t('library.allDates')}</button>
          {/if}
          <button class="btn btn-primary btn-sm" onclick={() => (datePickerOpen = false)} disabled={pickerYear == null}>{t('common.done')}</button>
        </div>
      </div>
    {/if}

    <div class="album-row" aria-label={t('library.mapsAria')}>
      <button class="album-tile" class:active={albumId === null} onclick={() => (albumId = null)}>{t('library.allMaps')}</button>
      {#each albums as a (a.id)}
        <button class="album-tile" class:active={albumId === a.id} onclick={() => (albumId = albumId === a.id ? null : a.id)}>
          <span>📁 {a.name}</span><span class="n">{a.photo_count}</span>
        </button>
      {/each}
      <button class="album-tile new" onclick={() => (showNewAlbum = !showNewAlbum)}>{t('library.newMap')}</button>
    </div>

    {#if showNewAlbum}
      <div class="card card-flat new-album">
        <div class="row wrap">
          <input
            class="input grow"
            style="min-width: 220px"
            placeholder={t('library.newMapPlaceholder')}
            aria-label={t('library.newMapAria')}
            bind:value={newAlbumName}
            oninput={checkSimilar}
            onkeydown={(e) => { if (e.key === 'Enter') createAlbum(!!similarAlbum); }}
          />
          {#if similarAlbum}
            <button class="btn btn-secondary" onclick={() => createAlbum(true)}>{t('library.yesSimilar', { name: similarAlbum.name })}</button>
            <button class="btn btn-secondary" onclick={() => createAlbum(false)} disabled={creatingAlbum}>{t('library.noNew')}</button>
          {:else}
            <button class="btn btn-primary" onclick={() => createAlbum(false)} disabled={creatingAlbum || !newAlbumName.trim()}>{t('library.create')}</button>
          {/if}
          <button class="btn btn-ghost" onclick={() => { showNewAlbum = false; newAlbumName = ''; similarAlbum = null; creatingError = null; }}>{t('common.cancel')}</button>
        </div>
        {#if similarAlbum}
          <p class="small" style="margin: 8px 0 0">{t('library.didYouMeanPrefix')} <strong>{similarAlbum.name}</strong>{t('library.didYouMeanSuffix')}</p>
        {/if}
        {#if creatingError}<p class="callout err" style="margin: 10px 0 0">{creatingError}</p>{/if}
      </div>
    {/if}

    {#if loadError}
      <div class="callout err">{t('library.loadError', { error: loadError })}</div>
    {:else if loading && items.length === 0}
      <div class="empty"><span class="spinner"></span></div>
    {:else if items.length === 0}
      <div class="empty">
        {#if activeFilterCount > 0}
          <h3>{t('library.noPhotosFound')}</h3>
          <button class="btn btn-secondary" onclick={clearFilters}>{t('library.clearFilters')}</button>
        {:else}
          <h3>{t('library.emptyLibrary')}</h3>
        {/if}
      </div>
    {:else}
      <div class:dim={loading}>
        {#each groups as g (g.key)}
          <section class="date-group" aria-label={g.label}>
            <h3 class="date-header">{g.label} <span class="date-count">{g.entries.length}</span></h3>
            <div class="photo-grid">
              {#each g.entries as { item, index } (item.photo.id)}
                <button class="photo-tile" onclick={() => openItem(index)} aria-label={t('library.tileOpenAria', { filename: item.photo.filename, date: item.photo.taken_local ? `, ${formatDate(item.photo.taken_local)}` : '' })}>
                  <div class="photo-thumb">
                    <PhotoThumb {backend} photoId={item.photo.id} tier="thumb" alt={item.photo.filename} ext={item.photo.ext} />
                    {#if isVideoExt(item.photo.ext)}
                      <span class="video-badge" aria-hidden="true">{t('library.videoBadge')}</span>
                    {/if}
                    {#if !item.volume_online}
                      <span class="badge offline">{t('library.onDrive', { name: item.volume_name })}</span>
                    {:else if item.photo.taken_year == null}
                      <span class="badge neutral">{t('common.noDate')}</span>
                    {/if}
                    {#if hasGps(item.photo)}
                      <span class="gps-dot" title={t('library.gpsTitle')}>📍</span>
                    {/if}
                  </div>
                  <div class="photo-meta">
                    <span class="date">{item.photo.taken_local ? formatDate(item.photo.taken_local) : t('common.unknownDate')}</span>
                    <span class="sub">{item.album_names.length ? item.album_names.join(', ') : item.volume_name}</span>
                  </div>
                </button>
              {/each}
            </div>
          </section>
        {/each}
      </div>
      {#if hasMore || loadingMore}
        <div class="load-more" bind:this={sentinel} aria-live="polite">
          {#if loadingMore}
            <span class="spinner"></span>
            <span class="muted">{t('library.loadingMore')}</span>
          {:else}
            <span class="muted small">{t('library.scrollForMore')}</span>
          {/if}
        </div>
      {/if}
    {/if}
  </section>
{/if}

<style>
  .strip-icon { font-size: 24px; }
  .album-tile.new { border-style: dashed; color: var(--primary); font-weight: 600; }
  .new-album { margin-bottom: 14px; }
  .dim { opacity: 0.55; transition: opacity 120ms ease; pointer-events: none; }
  .date-panel { margin: 0 0 18px; }
  .date-controls { display: flex; flex-wrap: wrap; align-items: flex-end; gap: 18px; margin-top: 12px; }
  .date-year { min-width: 190px; }
  .month-grid { display: grid; grid-template-columns: repeat(6, minmax(78px, 1fr)); gap: 8px; flex: 1 1 480px; }
  .month-chip { justify-content: space-between; min-height: 40px; padding: 6px 12px; }
  .month-chip[disabled] { opacity: 0.38; cursor: default; pointer-events: none; }
  .load-more { display: flex; align-items: center; justify-content: center; gap: 10px; min-height: 54px; padding: 12px 0 6px; }
  .date-group + .date-group { margin-top: 22px; }
  .date-header { display: flex; align-items: baseline; gap: 10px; font-size: 21px; margin: 6px 0 10px; padding-bottom: 6px; border-bottom: 1px solid var(--border); }
  .date-count { font-size: 15px; font-weight: 500; color: var(--muted); }
  .video-badge { position: absolute; left: 8px; top: 8px; background: rgba(19, 23, 26, 0.72); color: #fff; border-radius: 999px; padding: 3px 10px; font-size: 13px; font-weight: 600; }
</style>
