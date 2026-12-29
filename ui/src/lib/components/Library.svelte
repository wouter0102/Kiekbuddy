<script lang="ts">
  import { tick, onMount, onDestroy, untrack } from 'svelte';
  import type { Backend, LibraryItem, LibraryOverview, PhotoFilter } from '../types';
  import PhotoTile from './PhotoTile.svelte';
  import FolderBrowser from './FolderBrowser.svelte';
  import Icon from './Icon.svelte';
  import { formatDate, formatMonth, formatMonthShort, photoCount, volumeDisplayName } from '../format';
  import { toast, errorMessage } from '../state/toasts.svelte';
  import { t, getLocale } from '../i18n.svelte';

  let {
    backend,
    overview,
    dataVersion = 0,
    startVolume = null,
    onOpenViewer,
    onOpenWizard,
    onDeletePhotos,
    onAddPhotos,
  }: {
    backend: Backend;
    overview: LibraryOverview | null;
    dataVersion?: number;
    /** Open with only the photos on this drive. */
    startVolume?: string | null;
    onOpenViewer: (photoId: number, filter: PhotoFilter, contextLabel: string) => void;
    /** `null` = let the wizard ask which connected drive/card to use. */
    onOpenWizard: (volumeId: string | null) => void;
    /** `null` = let the user choose the drive first. */
    onDeletePhotos: (volumeId: string | null) => void;
    onAddPhotos: () => void;
  } = $props();

  let search = $state('');
  let year = $state<number | null>(null);
  let month = $state<number | null>(null);
  let day = $state<number | null>(null);
  let unknownDate = $state(false);
  let volumeId = $state<string | null>(untrack(() => startVolume));
  // Raw state: large libraries (tens of thousands of items) don't need deep
  // per-object reactivity; we replace the array on every page/filter change.
  let items = $state.raw<LibraryItem[]>([]);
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

  // ---- Windowed (virtualised) grid -------------------------------------------
  // Only date headers and rows near the viewport are mounted, so a 100k-photo
  // library keeps a few dozen DOM tiles instead of tens of thousands. The
  // layout is a flat list of positioned header/row blocks with a spacer height.
  const TILE_MIN = 190;
  const GAP = 14;
  const HEADER_H = 44;
  const GROUP_GAP = 8;
  const META_H = 73;
  const OVERSCAN = 700;
  let virtualEl = $state<HTMLElement | null>(null);
  let viewW = $state(1120);
  let viewStart = $state(0);
  let viewEnd = $state(940);
  let cols = $derived(Math.max(1, Math.floor((Math.max(viewW, 220) + GAP) / (TILE_MIN + GAP))));
  let tileW = $derived(Math.max(80, (Math.max(viewW, 220) - GAP * (cols - 1)) / cols));
  let rowH = $derived(tileW * 0.75 + META_H);

  interface VHeader {
    kind: 'header';
    key: string;
    top: number;
    height: number;
    extra: number;
    label: string;
    count: number;
  }
  interface VRow {
    kind: 'row';
    key: string;
    top: number;
    height: number;
    entries: LibraryItem[];
  }
  type VBlock = VHeader | VRow;

  function monthKey(item: LibraryItem): string {
    const y = item.photo.taken_year;
    const m = item.photo.taken_month;
    if (y != null && m != null) return `${y}-${String(m).padStart(2, '0')}`;
    // Undated photos: one group per folder, the only clue to what they are.
    const { volume_id, rel_path } = item.photo;
    return `unknown|${volume_id}|${rel_path.split('/').slice(0, -1).join('/').toLowerCase()}`;
  }

  let filterSeq = 0;
  interface LayoutState {
    seq: number;
    locale: string;
    cols: number;
    rowH: number;
    list: LibraryItem[];
    blocks: VBlock[];
    top: number;
    groupIdx: number;
    lastKey: string | null;
    lastHeader: number;
    lastRow: number;
    lastGroupCount: number;
  }
  let layoutMemo: LayoutState | null = null;

  function appendToLayout(
    state: LayoutState,
    item: LibraryItem,
    unknownLabel: string,
  ) {
    const key = monthKey(item);
    if (key !== state.lastKey || state.lastHeader < 0) {
      const folder = item.photo.rel_path.split('/').slice(0, -1).join(' › ');
      let label = `${unknownLabel} · ${folder || item.volume_name}`;
      if (!key.startsWith('unknown|')) {
        const [yy, mm] = key.split('-').map(Number);
        const txt = formatMonth(yy, mm);
        label = txt.charAt(0).toUpperCase() + txt.slice(1);
      }
      const extra = state.groupIdx > 0 ? GROUP_GAP : 0;
      const header: VHeader = { kind: 'header', key: `h:${key}:${state.groupIdx}`, top: state.top, height: extra + HEADER_H, extra, label, count: 0 };
      state.blocks.push(header);
      state.top += header.height;
      state.lastHeader = state.blocks.length - 1;
      state.lastRow = -1;
      state.lastKey = key;
      state.lastGroupCount = 0;
      state.groupIdx++;
    }
    const lastRow = state.lastRow >= 0 ? state.blocks[state.lastRow] : null;
    if (lastRow && lastRow.kind === 'row' && lastRow.entries.length < state.cols) {
      state.blocks[state.lastRow] = { ...lastRow, entries: [...lastRow.entries, item] };
    } else {
      const row: VRow = {
        kind: 'row',
        key: `r:${state.lastKey}:${state.lastGroupCount}`,
        top: state.top,
        height: state.rowH,
        entries: [item],
      };
      state.blocks.push(row);
      state.lastRow = state.blocks.length - 1;
      state.top += state.rowH + GAP;
    }
    state.lastGroupCount++;
    const header = state.blocks[state.lastHeader] as VHeader;
    state.blocks[state.lastHeader] = { ...header, count: state.lastGroupCount };
  }

  let layout = $derived.by(() => {
    const list = items;
    const seq = filterSeq;
    const locale = getLocale();
    const unknownLabel = t('common.unknownDate');
    const prev = layoutMemo;
    // Appending a page extends the existing layout instead of rebuilding every
    // month/row for all loaded items (O(new items) per page, not O(library)).
    const canExtend =
      prev !== null &&
      prev.seq === seq &&
      prev.locale === locale &&
      prev.cols === cols &&
      prev.rowH === rowH &&
      prev.list.length > 0 &&
      prev.list.length < list.length &&
      prev.list[0] === list[0] &&
      prev.list[prev.list.length - 1] === list[prev.list.length - 1];
    let state: LayoutState;
    if (canExtend && prev) {
      state = { ...prev, list, blocks: [...prev.blocks] };
      for (let i = prev.list.length; i < list.length; i++) {
        appendToLayout(state, list[i], unknownLabel);
      }
    } else if (
      prev !== null &&
      prev.seq === seq &&
      prev.locale === locale &&
      prev.cols === cols &&
      prev.rowH === rowH &&
      prev.list.length === list.length &&
      prev.list.every((x, i) => x === list[i])
    ) {
      return { blocks: prev.blocks, totalHeight: Math.max(0, prev.top - (prev.blocks.length ? GAP : 0)) };
    } else {
      state = {
        seq,
        locale,
        cols,
        rowH,
        list,
        blocks: [],
        top: 0,
        groupIdx: 0,
        lastKey: null,
        lastHeader: -1,
        lastRow: -1,
        lastGroupCount: 0,
      };
      for (const item of list) appendToLayout(state, item, unknownLabel);
    }
    layoutMemo = state;
    return { blocks: state.blocks, totalHeight: Math.max(0, state.top - (state.blocks.length ? GAP : 0)) };
  });

  let visibleBlocks = $derived.by<VBlock[]>(() => {
    const blocks = layout.blocks;
    const start = viewStart - OVERSCAN;
    const end = viewEnd + OVERSCAN;
    let lo = 0;
    let hi = blocks.length;
    // First block whose bottom reaches the overscan window.
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      const b = blocks[mid];
      if (b.top + b.height < start) lo = mid + 1;
      else hi = mid;
    }
    const out: VBlock[] = [];
    for (let j = lo; j < blocks.length && blocks[j].top <= end; j++) out.push(blocks[j]);
    return out;
  });

  function updateViewport() {
    viewEnd = window.innerHeight + 1;
    if (!virtualEl) {
      viewStart = 0;
      return;
    }
    const rect = virtualEl.getBoundingClientRect();
    viewStart = Math.max(0, -rect.top);
    viewEnd = viewStart + window.innerHeight;
  }

  onMount(() => {
    updateViewport();
    const onScroll = () => updateViewport();
    const onResize = () => updateViewport();
    window.addEventListener('scroll', onScroll, { passive: true });
    window.addEventListener('resize', onResize, { passive: true });
    onDestroy(() => {
      window.removeEventListener('scroll', onScroll);
      window.removeEventListener('resize', onResize);
    });
  });

  // After the layout or container width changes, refresh the visible window.
  $effect(() => {
    layout;
    void browseFolders;
    queueMicrotask(updateViewport);
  });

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
      day: unknownDate || year == null || month == null ? null : day,
      unknown_date: unknownDate,
      volume_id: volumeId,
    };
  }

  // Reload the first page whenever a filter changes (small debounce for
  // typing). Further pages load automatically as the user scrolls.
  $effect(() => {
    const f = buildFilter();
    const filterKey = JSON.stringify(f);
    const key = JSON.stringify([f, dataVersion]);
    if (key === lastFilterKey) return;
    // Same photos, but something was added or removed: keep the user's place.
    const update = lastFilterKey.startsWith(`[${filterKey},`) && untrack(() => items.length > 0);
    const count = update ? untrack(() => items.length) : 0;
    lastFilterKey = key;
    const token = ++reqToken;
    if (!update) {
      filterSeq++;
      loading = true;
      hasMore = false;
    }
    loadingMore = false;
    loadError = null;
    const limit = Math.max(PAGE, count);
    const t = setTimeout(() => {
      backend
        .library({ ...f, limit, offset: 0 })
        .then((res) => {
          if (token !== reqToken) return;
          items = res;
          hasMore = res.length >= limit;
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

  function isoDay(y: number, m: number, d: number): string {
    return `${y}-${String(m).padStart(2, '0')}-${String(d).padStart(2, '0')}`;
  }

  let dateButtonLabel = $derived.by(() => {
    if (year != null && month != null && day != null) {
      return formatDate(isoDay(year, month, day));
    }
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
      day = null;
    } else {
      unknownDate = false;
      year = y;
      month = null;
      day = null;
    }
  }

  function chooseMonth(m: number) {
    if (pickerYear == null) return;
    unknownDate = false;
    year = pickerYear;
    month = m;
    day = null;
    // Keep the panel open so a specific day can be chosen; "Done" (or
    // "Whole month") selects the entire month.
  }

  function chooseDay(d: number) {
    if (year == null || month == null) return;
    unknownDate = false;
    day = d;
    datePickerOpen = false;
  }

  function clearDateFilter() {
    year = null;
    month = null;
    day = null;
    unknownDate = false;
    pickerYear = null;
    datePickerOpen = false;
  }

  let daysInMonth = $derived(year != null && month != null ? new Date(year, month, 0).getDate() : 0);

  let pickerDays = $derived.by(() => {
    const map = new Map<number, number>();
    if (year != null && month != null) {
      for (const [y, m, d, count] of overview?.days ?? []) {
        if (y === year && m === month) map.set(d, count);
      }
    }
    return map;
  });

  let contextLabel = $derived.by(() => {
    if (unknownDate) return t('common.unknownDate');
    if (volumeId) {
      const v = overview?.volumes.find((x) => x.volume.id === volumeId);
      return t('library.contextDrive', { name: v ? volumeDisplayName(v.volume, t('common.driveFallback')) : volumeId });
    }
    if (year != null && month != null && day != null) {
      return t('library.contextDay', { date: formatDate(isoDay(year, month, day)) });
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
    day = null;
    unknownDate = false;
    volumeId = null;
    search = '';
    datePickerOpen = false;
    pickerYear = null;
  }

  /** Choosing works per drive: the shown one, or the only one there is. */
  function choosePhotosToDelete() {
    const online = (overview?.volumes ?? []).filter((v) => v.online && !v.looks_like_card);
    const shown = online.find((v) => v.volume.id === volumeId);
    onDeletePhotos(shown?.volume.id ?? (online.length === 1 ? online[0].volume.id : null));
  }

  function openItem(item: LibraryItem) {
    onOpenViewer(item.photo.id, buildFilter(), contextLabel);
  }
</script>

{#if overview}
  {#if cardVol && showCardStrip}
    <div class="card-strip" role="status">
      <span aria-hidden="true" class="strip-icon"><Icon name="card" size={26} /></span>
      <strong class="grow">{t('library.cardIn', { name: volumeDisplayName(cardVol.volume, t('common.driveFallback')) })}</strong>
      <button class="btn btn-primary" onclick={() => onOpenWizard(cardVol!.volume.id)}>{t('library.cardSave')}</button>
      <button class="btn btn-ghost" onclick={() => (dismissedCard = cardVol!.volume.id)}>{t('common.notNow')}</button>
    </div>
  {/if}

  {#if browseFolders}
    <FolderBrowser {backend} {overview} {dataVersion} onOpenViewer={onOpenViewer} onBack={exitFolders} />
  {:else}
  <section bind:this={gridEl} class="stack" aria-label={t('library.sectionAria')}>
    <div class="row between wrap">
      <div class="row" style="align-items: baseline">
        <h1 style="margin: 0">{t('library.title')}</h1>
        {#if !loading && !loadError}<span class="muted">{activeFilterCount === 0 && overview ? photoCount(overview.total_photos) : `${photoCount(items.length)}${hasMore ? '+' : ''}`}</span>{/if}
      </div>
      {#if activeFilterCount > 0}
        <button class="btn btn-ghost btn-sm" onclick={clearFilters}>{t('library.clear', { n: activeFilterCount })}</button>
      {/if}
    </div>

    <div class="filters">
      <input class="input search-box" type="search" placeholder={t('library.searchPlaceholder')} aria-label={t('library.searchAria')} bind:value={search} />
      <button class="chip" class:active={!unknownDate && year === null && month === null && day === null && volumeId === null} onclick={() => { year = null; month = null; day = null; unknownDate = false; volumeId = null; datePickerOpen = false; }}>{t('library.filterAll')}</button>
      <button class="chip date-jump" class:active={!unknownDate && (year !== null || month !== null || day !== null)} aria-expanded={datePickerOpen} onclick={toggleDatePicker}>
        <Icon name="calendar" /> {dateButtonLabel}
      </button>
      <button class="chip" onclick={enterFolders}><Icon name="folder" /> {t('library.browseFolders')}</button>
      <button class="chip" onclick={choosePhotosToDelete}><Icon name="trash" /> {t('library.choosePhotosToDelete')}</button>
      <button class="chip" class:active={unknownDate} onclick={() => { unknownDate = !unknownDate; year = null; month = null; day = null; datePickerOpen = false; }}>{t('common.unknownDate')} <span class="count">{overview.unknown_date_count}</span></button>
      <select class="select" style="width:auto; min-width:160px" aria-label={t('library.filterDriveAria')} bind:value={volumeId}>
        <option value={null}>{t('library.allDrives')}</option>
        {#each overview.volumes.filter((v) => !v.looks_like_card) as v (v.volume.id)}
          <option value={v.volume.id}>{volumeDisplayName(v.volume, t('common.driveFallback'))}{v.online ? '' : t('library.offlineSuffix')}</option>
        {/each}
      </select>
    </div>

    {#if datePickerOpen}
      <div class="card card-flat date-panel" role="group" aria-label={t('library.datePickerAria')}>
        <div class="row between wrap" style="align-items: center; gap: 10px">
          <strong><Icon name="calendar" /> {t('library.findByDate')}</strong>
          <button class="btn btn-ghost btn-sm" onclick={() => (datePickerOpen = false)} aria-label={t('common.close')}><Icon name="close" /></button>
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
        {#if year != null && month != null}
          <div class="day-section">
            <div class="row between wrap" style="margin-top: 14px">
              <strong>{t('library.pickDay')}</strong>
              <button
                type="button"
                class="chip"
                class:active={day === null}
                onclick={() => { day = null; datePickerOpen = false; }}
              >{t('library.wholeMonth')}</button>
            </div>
            <div class="day-grid" role="group" aria-label={t('library.dateDayAria')}>
              {#each Array(daysInMonth) as _, i}
                {@const d = i + 1}
                {@const count = pickerDays.get(d) ?? 0}
                <button
                  type="button"
                  class="chip day-chip"
                  class:active={day === d}
                  disabled={count === 0}
                  onclick={() => chooseDay(d)}
                  aria-label={`${formatDate(isoDay(year, month, d))} (${count})`}
                  title={formatDate(isoDay(year, month, d))}
                >{d} <span class="count">{count}</span></button>
              {/each}
            </div>
          </div>
        {/if}
        <div class="row gap-sm wrap" style="margin-top: 12px">
          {#if year != null || month != null || day != null}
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
          <h2>{t('library.noPhotosFound')}</h2>
          <button class="btn btn-secondary" onclick={clearFilters}>{t('library.clearFilters')}</button>
        {:else}
          <h2>{t('library.emptyLibrary')}</h2>
          <p>{t('library.addPhotosNote')}</p>
          <button class="btn btn-primary btn-lg" onclick={onAddPhotos}>{t('library.addPhotos')}</button>
        {/if}
      </div>
    {:else}
      <div class:dim={loading}>
        <div class="vgrid" bind:this={virtualEl} bind:clientWidth={viewW} style={`height: ${layout.totalHeight}px`}>
          {#each visibleBlocks as b (b.key)}
            {#if b.kind === 'header'}
              <div class="vblock vhead" style={`top: ${b.top}px; height: ${b.height}px; padding-top: ${b.extra}px`}>
                <h2 class="vhead-title">{b.label} <span class="date-count">{b.count}</span></h2>
              </div>
            {:else}
              <div
                class="vblock photo-grid vrow"
                style={`top: ${b.top}px; height: ${b.height}px; grid-template-columns: repeat(${cols}, minmax(0, 1fr)); gap: ${GAP}px`}
              >
                {#each b.entries as item (item.photo.id)}
                  <PhotoTile {backend} item={item} onopen={() => openItem(item)} />
                {/each}
              </div>
            {/if}
          {/each}
        </div>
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
  .day-section { margin-top: 4px; }
  .day-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(58px, 1fr)); gap: 8px; margin-top: 8px; }
  .day-chip { justify-content: space-between; min-height: 38px; padding: 5px 10px; }
  .day-chip[disabled] { opacity: 0.38; cursor: default; pointer-events: none; }
  .load-more { display: flex; align-items: center; justify-content: center; gap: 10px; min-height: 54px; padding: 12px 0 6px; }
  .vgrid { position: relative; width: 100%; }
  .vblock { position: absolute; left: 0; right: 0; }
  .vrow { align-items: start; }
  .vrow :global(.photo-tile) { height: 100%; }
  .vhead-title { display: flex; align-items: baseline; gap: 10px; font-size: 21px; margin: 0; padding: 2px 0 8px; border-bottom: 1px solid var(--border); }
  .date-count { font-size: 15px; font-weight: 500; color: var(--muted); }
</style>
