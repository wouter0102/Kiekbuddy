<script lang="ts">
  import Icon from './Icon.svelte';
  import { onMount, tick, untrack } from 'svelte';
  import type { Backend, FolderDrive, FolderListing, LibraryItem, LibraryOverview, PhotoFilter } from '../types';
  import PhotoTile from './PhotoTile.svelte';
  import { formatMonth, photoCount } from '../format';
  import { toast, errorMessage } from '../state/toasts.svelte';
  import { t } from '../i18n.svelte';

  // Secondary view inside My photos: browse the physical folders that exist on
  // the indexed drives, built from the library index (so offline drives keep
  // their folder structure and cached previews). One level at a time, no tree.
  let {
    backend,
    overview = null,
    dataVersion = 0,
    onOpenViewer,
    onBack,
  }: {
    backend: Backend;
    overview?: LibraryOverview | null;
    dataVersion?: number;
    onOpenViewer: (photoId: number, filter: PhotoFilter, contextLabel: string) => void;
    onBack: () => void;
  } = $props();

  const PAGE = 200;
  let drives = $state<FolderDrive[]>([]);
  let loadingDrives = $state(true);
  let drivesError = $state<string | null>(null);
  let volumeId = $state<string | null>(null);
  let path = $state('');
  let listing = $state<FolderListing | null>(null);
  let items = $state<LibraryItem[]>([]);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let loadingMore = $state(false);
  let hasMore = $state(false);
  let sentinel = $state<HTMLElement | null>(null);
  let folderHeading = $state<HTMLElement | null>(null);
  let reqToken = 0;

  onMount(async () => {
    try {
      drives = await backend.folder_drives();
    } catch (e) {
      drivesError = errorMessage(e);
    } finally {
      loadingDrives = false;
    }
  });

  let currentDrive = $derived(drives.find((d) => d.volume_id === volumeId) ?? null);
  let driveOnline = $derived.by(() => {
    if (!volumeId) return true;
    const ov = overview?.volumes.find((v) => v.volume.id === volumeId);
    return ov ? ov.online : (currentDrive?.online ?? false);
  });
  let driveName = $derived(currentDrive?.name ?? '');
  let crumbs = $derived.by(() => {
    const parts = path ? path.split('/') : [];
    let acc = '';
    return parts.map((name, i) => {
      acc = acc ? `${acc}/${name}` : name;
      return { name, rel_path: acc, current: i === parts.length - 1 };
    });
  });
  let folderHeadingLabel = $derived.by(() => {
    if (!path) return driveName;
    const parts = path.split('/');
    return parts[parts.length - 1] ?? path;
  });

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

  function folderFilter(vol: string, rel: string): PhotoFilter {
    return { volume_id: vol, folder: rel, folder_direct: true };
  }

  function contextFor(vol: string, rel: string): string {
    const name = drives.find((d) => d.volume_id === vol)?.name ?? vol;
    return rel ? `${name} › ${rel.split('/').join(' › ')}` : name;
  }

  async function loadFolder(vol: string, rel: string) {
    const token = ++reqToken;
    loading = true;
    loadingMore = false;
    hasMore = false;
    error = null;
    try {
      const [list, photos] = await Promise.all([
        backend.folder_listing(vol, rel ? rel : null),
        backend.library({ ...folderFilter(vol, rel), limit: PAGE, offset: 0 }),
      ]);
      if (token !== reqToken) return;
      listing = list;
      path = list.rel_path;
      items = photos;
      hasMore = photos.length >= PAGE;
      loading = false;
      await tick();
      folderHeading?.focus({ preventScroll: true });
    } catch (e) {
      if (token !== reqToken) return;
      error = errorMessage(e);
      loading = false;
    }
  }

  // Photos were added or removed: show that without losing the user's place.
  let shownVersion = untrack(() => dataVersion);
  $effect(() => {
    if (dataVersion === shownVersion) return;
    shownVersion = dataVersion;
    untrack(() => void update());
  });
  async function update() {
    const [vol, rel, token] = [volumeId, path, reqToken];
    const limit = Math.max(PAGE, items.length);
    try {
      drives = await backend.folder_drives();
      if (!vol || loading) return;
      const [list, photos] = await Promise.all([
        backend.folder_listing(vol, rel ? rel : null),
        backend.library({ ...folderFilter(vol, rel), limit, offset: 0 }),
      ]);
      if (token !== reqToken) return;
      listing = list;
      items = photos;
      hasMore = photos.length >= limit;
    } catch {
      /* what is on the screen stays */
    }
  }

  function openDrive(vol: string) {
    volumeId = vol;
    path = '';
    listing = null;
    items = [];
    window.scrollTo(0, 0);
    void loadFolder(vol, '');
  }

  function goDrives() {
    reqToken++;
    volumeId = null;
    path = '';
    listing = null;
    items = [];
    loading = false;
    loadingMore = false;
    hasMore = false;
    error = null;
    window.scrollTo(0, 0);
    void tick().then(() => folderHeading?.focus({ preventScroll: true }));
  }

  function navigate(rel: string) {
    if (!volumeId) return;
    path = rel;
    window.scrollTo(0, 0);
    void loadFolder(volumeId, rel);
  }

  async function loadMore() {
    if (!volumeId || loading || loadingMore || !hasMore) return;
    const token = reqToken;
    loadingMore = true;
    try {
      const res = await backend.library({
        ...folderFilter(volumeId, path),
        limit: PAGE,
        offset: items.length,
      });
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

  $effect(() => {
    const el = sentinel;
    if (!el || !hasMore || loading || loadingMore || !volumeId) return;
    const count = items.length;
    if (count === 0) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) loadMore();
      },
      { rootMargin: '600px 0px' },
    );
    io.observe(el);
    return () => io.disconnect();
  });

  function openItem(index: number) {
    const item = items[index];
    if (item && volumeId) {
      onOpenViewer(item.photo.id, folderFilter(volumeId, path), contextFor(volumeId, path));
    }
  }
</script>

<section class="stack" aria-label={t('library.foldersTitle')}>
  <div><button type="button" class="back-link" onclick={onBack}><Icon name="back" /> {t('library.backToDates')}</button></div>
  <h1 style="margin: 0">{t('library.foldersTitle')}</h1>
  <p class="muted" style="margin: 0">{t('library.foldersIntro')}</p>

  {#if loadingDrives}
    <div class="empty"><span class="spinner"></span></div>
  {:else if drivesError}
    <div class="callout err">{drivesError}</div>
  {:else if drives.length === 0}
    <div class="empty"><h3>{t('library.emptyLibrary')}</h3></div>
  {:else if volumeId == null}
    <h2 class="folder-heading" tabindex="-1" bind:this={folderHeading}>{t('library.chooseDrive')}</h2>
    <div class="folder-list">
      {#each drives as d (d.volume_id)}
        <button class="folder-row" onclick={() => openDrive(d.volume_id)}>
          <span class="folder-icon" aria-hidden="true"><Icon name="drive" /></span>
          <span class="folder-main">
            <strong class="folder-name">{d.name}</strong>
            <span class="folder-count muted">{photoCount(d.photo_count)}</span>
          </span>
          {#if !d.online}
            <span class="badge warn">{t('common.notConnectedLower')}</span>
          {/if}
          <span class="chev" aria-hidden="true"><Icon name="right" /></span>
        </button>
      {/each}
    </div>
  {:else}
    <nav class="breadcrumb" aria-label={t('library.breadcrumbAria')}>
      <button class="crumb" onclick={goDrives}>{t('library.allDrivesCrumb')}</button>
      <span class="crumb-sep" aria-hidden="true"><Icon name="right" /></span>
      <button class="crumb" onclick={() => navigate('')}>{driveName}</button>
      {#each crumbs as c (c.rel_path)}
        <span class="crumb-sep" aria-hidden="true"><Icon name="right" /></span>
        <button
          class="crumb"
          class:current={c.current}
          aria-current={c.current ? 'page' : undefined}
          onclick={() => navigate(c.rel_path)}
        >{c.name}</button>
      {/each}
    </nav>

    {#if !driveOnline}
      <div class="callout warn" role="status">{t('library.folderOfflineNote', { volume: driveName })}</div>
    {/if}

    {#if error}
      <div class="callout err">{error}</div>
      <button class="btn btn-secondary" onclick={() => navigate(path)}>{t('common.retry')}</button>
    {:else if loading}
      <div class="empty"><span class="spinner"></span></div>
    {:else if listing}
      <div class="row between wrap" style="align-items: center">
        <h2 class="folder-heading" tabindex="-1" bind:this={folderHeading}>
          {folderHeadingLabel}
          <span class="muted small" style="font-weight: 500">{photoCount(listing.total_photo_count)}</span>
        </h2>
        {#if listing.parent != null}
          <button class="btn btn-ghost btn-sm" onclick={() => navigate(listing!.parent ?? '')}>
            <Icon name="back" /> {t('library.upOneLevel')}
          </button>
        {/if}
      </div>

      {#if listing.folders.length > 0}
        <div class="folder-list">
          {#each listing.folders as f (f.rel_path.toLowerCase())}
            <button class="folder-row" onclick={() => navigate(f.rel_path)}>
              <span class="folder-icon" aria-hidden="true"><Icon name="folder" /></span>
              <span class="folder-main">
                <strong class="folder-name">{f.name}</strong>
                <span class="folder-count muted">{photoCount(f.photo_count)}</span>
              </span>
              <span class="chev" aria-hidden="true"><Icon name="right" /></span>
            </button>
          {/each}
        </div>
      {/if}

      {#if items.length > 0}
        <h3 class="photos-here-title">
          {path ? t('library.photosDirectlyFolder') : t('library.photosDirectlyDrive')}
          <span class="muted small" style="font-weight: 500">{photoCount(listing.direct_photo_count)}</span>
        </h3>
        {#each groups as g (g.key)}
          <section class="date-group" aria-label={g.label}>
            <h4 class="date-header-folder">
              {g.label}
              <span class="muted small" style="font-weight: 500">{g.entries.length}</span>
            </h4>
            <div class="photo-grid">
              {#each g.entries as { item, index } (item.photo.id)}
                <PhotoTile {backend} {item} onopen={() => openItem(index)} />
              {/each}
            </div>
          </section>
        {/each}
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
      {:else if listing.folders.length > 0}
        <p class="muted">{t('library.photosInSubfolders')}</p>
      {:else}
        <div class="empty"><h3>{t('library.folderEmpty')}</h3></div>
      {/if}
    {/if}
  {/if}
</section>

<style>
  .folder-list { display: flex; flex-direction: column; gap: 10px; }
  .folder-row {
    display: flex; align-items: center; gap: 12px; width: 100%; text-align: left;
    padding: 14px 16px; min-height: 64px; background: var(--surface);
    border: 1.5px solid var(--border); border-radius: 14px; cursor: pointer;
    color: var(--ink); font: inherit; transition: border-color 120ms ease, background 120ms ease;
  }
  .folder-row:hover, .folder-row:focus-visible {
    border-color: var(--primary); background: var(--primary-soft);
  }
  .folder-row:focus-visible { outline: 3px solid var(--focus); outline-offset: 2px; }
  .folder-icon { font-size: 24px; flex: 0 0 auto; }
  .folder-main { display: flex; flex-direction: column; gap: 2px; flex: 1 1 auto; min-width: 0; }
  .folder-name { font-size: 18px; font-weight: 700; overflow-wrap: anywhere; }
  .folder-count { font-size: 15px; }
  .chev { font-size: 26px; color: var(--muted); flex: 0 0 auto; }
  .breadcrumb { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; }
  .crumb {
    border: none; background: transparent; color: var(--primary-hover); font: inherit;
    font-weight: 600; padding: 6px 8px; border-radius: 8px; cursor: pointer;
    text-decoration: underline; text-underline-offset: 2px; min-height: 40px;
  }
  .crumb:hover, .crumb:focus-visible { background: var(--primary-soft); }
  .crumb:focus-visible { outline: 3px solid var(--focus); outline-offset: 2px; }
  .crumb.current { color: var(--ink); text-decoration: none; cursor: default; }
  .crumb-sep { color: var(--muted); }
  .folder-heading { margin: 0; font-size: 21px; display: flex; align-items: baseline; gap: 8px; flex-wrap: wrap; }
  .folder-heading:focus { outline: none; }
  .photos-here-title { margin: 8px 0 4px; font-size: 19px; display: flex; align-items: baseline; gap: 8px; flex-wrap: wrap; }
  .date-group + .date-group { margin-top: 16px; }
  .date-header-folder {
    font-size: 17px; margin: 8px 0; padding-bottom: 5px;
    border-bottom: 1px solid var(--border); display: flex; align-items: baseline; gap: 8px;
  }
  .load-more { display: flex; align-items: center; justify-content: center; gap: 10px; min-height: 54px; padding: 12px 0 6px; }
</style>
