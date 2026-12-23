<script lang="ts">
  import { tick } from 'svelte';
  import type { Backend, LibraryItem, LibraryOverview, PhotoFilter } from '../types';
  import PhotoTile from './PhotoTile.svelte';
  import FolderBrowser from './FolderBrowser.svelte';
  import { formatMonth, formatMonthShort, photoCount } from '../format';
  import { toast, errorMessage } from '../state/toasts.svelte';
  import { t } from '../i18n.svelte';

  let {
    backend,
    overview,
    onOpenViewer,
    onOpenWizard,
  }: {
    backend: Backend;
    overview: LibraryOverview | null;
    onOpenViewer: (photoId: number, filter: PhotoFilter, contextLabel: string) => void;
    /** `null` = let the wizard ask which connected drive/card to use. */
    onOpenWizard: (volumeId: string | null) => void;
  } = $props();

  let search = $state('');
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

  // Secondary "Browse folders" view; date filters/items stay in memory while
  // browsing folders and the scroll position is restored on return.
  let browseFolders = $state(false);
  let dateScrollY = 0;

  async function enterFolders() {
    dateScrollY = window.scrollY;
    datePickerOpen = false;
    browseFolders = true;
    await tick();
    window.scrollTo(0, 0);
  }

  async function exitFolders() {
    browseFolders = false;
    await tick();
    window.scrollTo(0, dateScrollY);
  }

  // "Niet nu" on the card strip hides it for this card until it is reinserted.
  let dismissedCard = $state<string | null>(null);

  let cardVol = $derived(overview?.volumes.find((v) => v.looks_like_card && v.online) ?? null);
  let showCardStrip = $derived(!!cardVol && dismissedCard !== cardVol.volume.id);

  function buildFilter(): PhotoFilter {
    return {
      search: search.trim() || null,
      album_id: null,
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
    (year != null || month != null ? 1 : 0) + (unknownDate ? 1 : 0) + (volumeId ? 1 : 0) + (search.trim() ? 1 : 0)
  );

  function clearFilters() {
    year = null;
    month = null;
    unknownDate = false;
    volumeId = null;
    search = '';
    datePickerOpen = false;
    pickerYear = null;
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

  {#if browseFolders}
    <FolderBrowser {backend} {overview} onOpenViewer={onOpenViewer} onBack={exitFolders} />
  {:else}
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
      <button class="chip" class:active={!unknownDate && year === null && month === null && volumeId === null} onclick={() => { year = null; month = null; unknownDate = false; volumeId = null; datePickerOpen = false; }}>{t('library.filterAll')}</button>
      <button class="chip date-jump" class:active={!unknownDate && (year !== null || month !== null)} aria-expanded={datePickerOpen} onclick={toggleDatePicker}>
        📅 {dateButtonLabel}
      </button>
      <button class="chip" onclick={enterFolders}>📁 {t('library.browseFolders')}</button>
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
                <PhotoTile {backend} {item} onopen={() => openItem(index)} />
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
  .date-group { content-visibility: auto; contain-intrinsic-size: auto 420px; }
  .date-group + .date-group { margin-top: 22px; }
  .date-header { display: flex; align-items: baseline; gap: 10px; font-size: 21px; margin: 6px 0 10px; padding-bottom: 6px; border-bottom: 1px solid var(--border); }
  .date-count { font-size: 15px; font-weight: 500; color: var(--muted); }
</style>
