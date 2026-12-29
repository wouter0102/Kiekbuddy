<script lang="ts">
  import { keepFocus } from './lib/focus';
  import Icon from './lib/components/Icon.svelte';
  import { onMount, onDestroy, untrack } from 'svelte';
  import { getBackend, isTauri } from './lib/api';
  import type { ConnectedVolume, Backend, LibraryItem, LibraryOverview, DeleteRequest, PhotoFilter, Settings, UnfinishedJob, UpdateInfo } from './lib/types';
  import Library from './lib/components/Library.svelte';
  import Start from './lib/components/Start.svelte';
  import Cleanup from './lib/components/Cleanup.svelte';
  import Viewer from './lib/components/Viewer.svelte';
  import DeleteFlow from './lib/components/DeleteFlow.svelte';
  import AddPhotos from './lib/components/AddPhotos.svelte';
  import IngestWizard from './lib/components/IngestWizard.svelte';
  import Drives from './lib/components/Drives.svelte';
  import Help from './lib/components/Help.svelte';
  import SettingsPage from './lib/components/Settings.svelte';
  import { toastState, dismissToast, toast, errorMessage } from './lib/state/toasts.svelte';
  import { clearImageCache } from './lib/state/images';
  import { t, setLocale } from './lib/i18n.svelte';
  import { indexing, startIndexing, updateScanProgress, dismissIndexing, activeScanText, scanSummaryText } from './lib/state/indexing.svelte';
  import { isPhotoSource, photoCount, volumeDisplayName } from './lib/format';

  type Route = 'start' | 'home' | 'drives' | 'help' | 'settings' | 'cleanup' | 'add';

  let backend = $state<Backend | null>(null);
  let bootError = $state<string | null>(null);
  let ready = $state(false);
  let route = $state<Route>('start');
  let cleanupVolumeId = $state<string | null>(null);

  let overview = $state<LibraryOverview | null>(null);
  let settings = $state<Settings | null>(null);

  let viewer = $state<{ items: LibraryItem[]; startIndex: number; contextLabel: string } | null>(null);
  let wizardOpen = $state(false);
  // null = open on the source step so the worker picks the card/drive for this import.
  let wizardVolumeId = $state<string | null>(null);
  // An import that stopped before all photos were copied, and the one being finished.
  let unfinished = $state<UnfinishedJob | null>(null);
  let resumeJob = $state<UnfinishedJob | null>(null);
  let dataVersion = $state(0);
  let deletion = $state<{ id: number; request: DeleteRequest } | null>(null);
  let deletionCount = 0;
  let knownCards = $state<Set<string>>(new Set());
  /** The save window is waiting for a card or drive. */
  let wizardWatching = $state(false);
  let firstPoll = true;
  let pollTimer: ReturnType<typeof setInterval> | null = null;
  let polling = false;
  let lastVolSig: string | null = null;

  // Updates are checked quietly in the background: shortly after start and
  // every few hours while the app stays open. A calm strip offers one click to
  // install; nothing downloads or restarts until the user asks for it.
  let pendingUpdate = $state<UpdateInfo | null>(null);
  let updateBannerDismissed = $state(false);
  let updateKickoff: ReturnType<typeof setTimeout> | null = null;
  let updateTimer: ReturnType<typeof setInterval> | null = null;
  let unlistenScan: (() => void) | null = null;

  onMount(() => keepFocus());

  onMount(async () => {
    try {
      backend = await getBackend();
      void backend.hold_scan(false).catch(() => {});
      await refreshAll();
      await checkUnfinished();
      ready = true;
      pollTimer = setInterval(pollVolumes, 2000);
      if (isTauri()) {
        import('@tauri-apps/api/event')
          .then(({ listen }) =>
            listen<{ volume_id: string; photos_seen: number }>('scan-progress', (e) => {
              updateScanProgress(e.payload.volume_id, e.payload.photos_seen);
            }),
          )
          .then((un) => { unlistenScan = un; })
          .catch(() => {});
      }
      updateKickoff = setTimeout(() => void checkUpdateAuto(), 6000);
      updateTimer = setInterval(() => void checkUpdateAuto(), 6 * 60 * 60 * 1000);
    } catch (e) {
      bootError = errorMessage(e);
    }
  });

  onDestroy(() => {
    if (pollTimer) clearInterval(pollTimer);
    if (updateKickoff) clearTimeout(updateKickoff);
    if (updateTimer) clearInterval(updateTimer);
    if (unlistenScan) unlistenScan();
  });

  async function checkUpdateAuto() {
    if (!backend) return;
    try {
      const info = await backend.check_update();
      if (info && info.installable) pendingUpdate = info;
    } catch {
      /* offline or update server unreachable: stay quiet */
    }
  }

  /** Installing happens in Settings only, behind the PIN when there is one. */
  function openUpdates() {
    settingsStart = 'updates';
    go('settings');
  }

  // Follow the saved language setting (default English). Only react when the
  // saved value actually changes: refreshing settings (e.g. after handling a
  // question or saving locations) must not reset a live language change that
  // has not been saved yet.
  let appliedSavedLanguage: string | null = null;
  $effect(() => {
    const lang = settings?.language ?? 'en';
    untrack(() => {
      if (lang !== appliedSavedLanguage) {
        appliedSavedLanguage = lang;
        setLocale(lang);
      }
    });
  });

  async function refreshAll() {
    if (!backend) return;
    const [ov, st] = await Promise.all([backend.app_overview(), backend.settings()]);
    overview = ov;
    settings = st;
  }

  async function checkUnfinished() {
    try {
      unfinished = (await backend?.unfinished_job()) ?? null;
    } catch (e) {
      toast(errorMessage(e), 'err');
    }
  }

  function finishUnfinished() {
    if (!unfinished) return;
    resumeJob = unfinished;
    openWizard(unfinished.job.source_volume_id ?? null);
  }

  async function abandonUnfinished() {
    if (!backend || !unfinished) return;
    try {
      await backend.abandon_job(unfinished.job.id);
      await checkUnfinished();
    } catch (e) {
      toast(errorMessage(e), 'err');
    }
  }

  /** Called by children after an action changed data. */
  async function onChanged() {
    await refreshAll();
  }

  async function pollVolumes() {
    if (!backend || polling || (wizardOpen && !wizardWatching)) return;
    polling = true;
    try {
      // Re-enumerate mounted drives/cards first: in the desktop app app_overview
      // only reads the database, so without this a drive plugged in after start
      // (or a card) would never be noticed until "Opnieuw kijken". Only rebuild
      // the overview (counts over the whole library) when the volume set actually
      // changed, so polling stays cheap while a huge library is being indexed.
      const vols = await backend.refresh_volumes();
      const sig = vols
        .map((v) => `${v.volume.id}:${v.online ? 1 : 0}:${v.looks_like_card ? 1 : 0}`)
        .sort()
        .join('|');
      let ov = overview;
      if (sig !== lastVolSig || !ov) {
        lastVolSig = sig;
        ov = await backend.app_overview();
        overview = ov;
      }
      const onlineCards = photoSources(vols);
      if (!firstPoll && !wizardOpen) {
        for (const id of onlineCards) {
          if (!knownCards.has(id) && !viewer) {
            // A card was just inserted: open the wizard automatically.
            knownCards = new Set(onlineCards);
            wizardVolumeId = id;
            wizardOpen = true;
            return;
          }
        }
      }
      knownCards = onlineCards;
      firstPoll = false;
    } catch {
      /* transient polling errors are ignored */
    } finally {
      polling = false;
    }
  }

  function photoSources(vols: ConnectedVolume[]): Set<string> {
    return new Set(vols.filter((v) => isPhotoSource(v, settings)).map((v) => v.volume.id));
  }

  let settingsStart = $state<'general' | 'locations' | 'updates'>('general');

  // ---- Photos added or removed outside Kiekbuddy -------------------------------
  // Looked for at start, when a drive appears, when the user comes back to the
  // window (from the file manager, perhaps), and every ten minutes. Files that
  // did not change are not read, so this is quick.
  const AGAIN_AFTER = 10_000;
  const EVERY = 10 * 60_000;
  let lookedAt = $state<number | null>(null);
  let lookDue = $state(false);
  // Not while these are open: they work with a list of photos themselves.
  const mayLook = $derived(
    ready && !wizardOpen && !viewer && !deletion && !['settings', 'add', 'cleanup'].includes(route),
  );
  /** Drives that were looked at since they were connected. */
  const checked = new Set<string>();

  function ownDrives() {
    const online = new Map((overview?.volumes ?? []).filter((v) => v.online).map((v) => [v.volume.id, v.volume]));
    for (const id of checked) if (!online.has(id)) checked.delete(id);
    return (settings?.index_volumes ?? [])
      .filter((id) => online.has(id))
      .map((id) => ({ id, name: volumeDisplayName(online.get(id)!, t('common.driveFallback')), scope: '' }));
  }

  $effect(() => {
    const drives = ownDrives();
    if (indexing.running) {
      for (const x of indexing.items) checked.add(x.id);
      return;
    }
    if (!mayLook) return;
    const targets = lookDue ? drives : drives.filter((x) => !checked.has(x.id));
    lookDue = false;
    if (targets.length > 0) untrack(() => void lookForChanges(targets));
  });

  function lookAgain() {
    if (document.visibilityState === 'hidden' || indexing.running) return;
    if (lookedAt == null || Date.now() - lookedAt >= AGAIN_AFTER) lookDue = true;
  }

  onMount(() => {
    const timer = setInterval(() => {
      if (document.hasFocus()) lookAgain();
    }, EVERY);
    window.addEventListener('focus', lookAgain);
    document.addEventListener('visibilitychange', lookAgain);
    return () => {
      clearInterval(timer);
      window.removeEventListener('focus', lookAgain);
      document.removeEventListener('visibilitychange', lookAgain);
    };
  });

  async function lookForChanges(targets: { id: string; name: string; scope: string }[]) {
    if (!backend || indexing.running) return;
    for (const x of targets) checked.add(x.id);
    const summary = await startIndexing(backend, targets, undefined, true);
    lookedAt = Date.now();
    for (const { name, added, gone } of summary.news ?? []) {
      const parts = [
        added > 0 ? t('app.newPhotos', { name, count: photoCount(added) }) : '',
        gone > 0 ? t('app.gonePhotos', { name, count: photoCount(gone) }) : '',
      ];
      toast(parts.filter(Boolean).join(' '), 'info', 8000);
    }
    if (summary.failed) {
      // Pulled out while looking is not a problem to report.
      const online = await backend.refresh_volumes().catch(() => []);
      const failed = indexing.items.filter((x) => x.status === 'failed');
      if (failed.every((x) => !online.some((v) => v.online && v.volume.id === x.id))) dismissIndexing();
      else indexing.quiet = false;
    } else dismissIndexing();
    if (summary.changed) await refreshAll().catch(() => {});
  }

  // Photos show up while a drive is still being counted, not only at the end.
  $effect(() => {
    if (!indexing.running) return;
    let shown = 0;
    const timer = setInterval(() => {
      const seen = indexing.items.reduce((n, x) => n + x.seen + x.count, 0);
      if (route !== 'home' || viewer || wizardOpen || indexing.quiet || seen === shown) return;
      shown = seen;
      void refreshAll().catch(() => {});
      dataVersion++;
    }, 4000);
    return () => {
      clearInterval(timer);
      if (indexing.summary?.changed || shown > 0) untrack(() => dataVersion++);
      void untrack(() => backend)?.prepare_thumbs().catch(() => {});
    };
  });

  async function addPhotos() {
    // With a PIN, choosing locations stays behind it.
    if (backend && !(await backend.pin_is_set().catch(() => true))) {
      go('add');
      return;
    }
    settingsStart = 'locations';
    go('settings');
  }

  /** Set when My photos was opened from a drive. */
  let homeVolume = $state<string | null>(null);

  function go(r: Route) {
    homeVolume = null;
    if (r !== 'settings') settingsStart = 'general';
    route = r;
    window.scrollTo({ top: 0 });
  }

  let cleanupAction = $state<'remove' | 'unwanted'>('remove');

  /** Where Free up space was opened from: Back and Cancel return there. */
  let cleanupFrom = $state<Route>('start');

  function openCleanup(volumeId: string | null = null, action: 'remove' | 'unwanted' = 'remove') {
    cleanupFrom = route;
    cleanupVolumeId = volumeId;
    cleanupAction = action;
    go('cleanup');
  }

  /** Open the ingest wizard. `null` = let the worker choose the source drive right now. */
  function openWizard(volumeId: string | null) {
    wizardVolumeId = volumeId;
    wizardOpen = true;
  }

  async function wizardDone(viewJobId?: string) {
    wizardOpen = false;
    wizardWatching = false;
    wizardVolumeId = null;
    resumeJob = null;
    clearImageCache();
    dataVersion++;
    try {
      await refreshAll();
      await checkUnfinished();
      // Everything that was already connected is known now: don't auto-open for it.
      knownCards = photoSources(overview?.volumes ?? []);
      firstPoll = false;
      void backend?.prepare_thumbs().catch(() => {});
      if (viewJobId) await viewSaved(viewJobId);
    } catch (e) {
      toast(errorMessage(e), 'err');
    }
  }

  /** Show exactly the photos that were just saved. */
  async function viewSaved(jobId: string) {
    if (!backend) return;
    const view = await backend.job_view(jobId);
    const ids = view.items.map((i) => i.photo_id).filter((id): id is number => id != null);
    const items = ids.length > 0 ? await backend.library_by_ids(ids.slice(0, 2000)) : [];
    go('home');
    if (items.length > 0) viewer = { items, startIndex: 0, contextLabel: t('wizard.justSaved') };
  }

  function askDelete(request: DeleteRequest) {
    deletion = { id: ++deletionCount, request };
  }

  /** Delete the photo that is open in the viewer. */
  async function deleteFromViewer(item: LibraryItem) {
    if (!backend) return;
    const { volume_id, rel_path, filename, taken_local, size_bytes, ext, id } = item.photo;
    try {
      const overview = await backend.delete_overview(volume_id);
      const at = viewer?.items.findIndex((i) => i.photo.id === id) ?? 0;
      askDelete({
        volumeId: volume_id,
        items: [{ photo_id: id, rel_path, filename, taken_local, size_bytes, ext }],
        hasBin: overview.has_bin,
        saved: new Set(overview.saved),
        onRemoved: (rels) => {
          if (rels.length === 0) return;
          dataVersion++;
          if (viewer) viewer.items = viewer.items.filter((i) => i.photo.id !== id);
          if (viewer && viewer.items.length === 0) viewer = null;
          void refreshAll();
        },
        onRestored: (rels) => {
          if (rels.length === 0) return;
          dataVersion++;
          if (viewer) viewer.items = [...viewer.items.slice(0, at), item, ...viewer.items.slice(at)];
          void refreshAll();
        },
      });
    } catch (e) {
      toast(errorMessage(e), 'err');
    }
  }

  async function openViewer(photoId: number, filter: PhotoFilter, contextLabel: string) {
    if (!backend) return;
    try {
      // The whole filtered library is the viewer context (up to 2000 photos),
      // not just the page that is currently loaded in the grid.
      const ids = await backend.viewer_context(filter, 2000, photoId);
      if (ids.length === 0) return;
      const items = await backend.library_by_ids(ids);
      const startIndex = Math.max(0, ids.indexOf(photoId));
      viewer = { items, startIndex, contextLabel };
    } catch (e) {
      toast(errorMessage(e), 'err');
    }
  }

</script>

{#if bootError}
  <div class="boot-error">
    <div class="card">
      <h1>{t('app.bootTitle')}</h1>
      <p class="muted">{bootError}</p>
      <button class="btn btn-primary" onclick={() => location.reload()}>{t('app.bootRetry')}</button>
    </div>
  </div>
{:else if !ready || !backend}
  <div class="boot">
    <span class="spinner" style="width: 34px; height: 34px"></span>
    <p style="margin-top: 14px">{t('app.loading')}</p>
  </div>
{:else}
  {#snippet unfinishedStrip()}
    {#if unfinished && !wizardOpen}
      <div class="update-strip" role="status">
        <span class="grow">
          <strong>{t('unfinished.title')}</strong><br />
          {t('unfinished.body', { copied: unfinished.copied, left: unfinished.left })}
        </span>
        <button class="btn btn-primary btn-sm" onclick={finishUnfinished}>{t('unfinished.finish')}</button>
        <button class="btn btn-ghost btn-sm" onclick={abandonUnfinished}>{t('unfinished.dismiss')}</button>
      </div>
    {/if}
  {/snippet}

  {#if route === 'start'}
    {@render unfinishedStrip()}
    <Start
      cardConnected={overview?.volumes.some((v) => v.looks_like_card && v.online) ?? false}
      hasVolumes={(overview?.volumes.length ?? 0) > 0}
      onLook={() => go('home')}
      onSave={() => openWizard(null)}
      onFreeSpace={() => openCleanup(null)}
      onHelp={() => go('help')}
      onSettings={() => go('settings')}
    />
  {:else}
  <div class="app" inert={viewer || wizardOpen ? true : undefined} aria-hidden={viewer || wizardOpen ? 'true' : undefined}>
    <header class="topbar">
      <button class="brand" onclick={() => go('start')} aria-label={t('app.brandAria')}>
        <span class="brand-mark" aria-hidden="true"><Icon name="photos" size={22} /></span>
        <span>Kiekbuddy</span>
      </button>
      <nav class="nav" aria-label={t('app.nav.main')}>
        <button class="nav-btn" class:active={route === 'home'} aria-current={route === 'home' ? 'page' : undefined} onclick={() => go('home')}>{t('app.nav.photos')}</button>
        <button class="nav-btn" class:active={route === 'drives'} aria-current={route === 'drives' ? 'page' : undefined} onclick={() => go('drives')}>{t('app.nav.drives')}</button>
        <button class="nav-btn" class:active={route === 'help'} aria-current={route === 'help' ? 'page' : undefined} onclick={() => go('help')}>{t('app.nav.help')}</button>
      </nav>
      <div class="topbar-right">
        <button class="nav-btn" class:active={route === 'settings'} aria-current={route === 'settings' ? 'page' : undefined} onclick={() => go('settings')} title={t('app.nav.settingsTitle')}>
          <Icon name="settings" /> {t('app.nav.settings')}{#if overview && overview.open_questions > 0}<span class="badge warn" style="margin-left: 6px" title={t('app.nav.openQuestions')}>{overview.open_questions}</span>{/if}
        </button>
      </div>
    </header>

    {#if pendingUpdate && !updateBannerDismissed}
      <div class="update-strip" role="status">
        <Icon name="update" size={22} />
        <span class="grow">{t('settings.updateAvailable', { version: pendingUpdate.version })}</span>
        <button class="btn btn-primary btn-sm" onclick={openUpdates}>{t('app.countingOpen')}</button>
        <button class="btn btn-ghost btn-sm" onclick={() => (updateBannerDismissed = true)}>{t('app.updateLater')}</button>
      </div>
    {/if}

    {#if route !== 'settings' && route !== 'add' && indexing.items.length > 0 && !indexing.dismissed && !indexing.quiet}
      <div class="update-strip indexing-strip" role="status" aria-live="polite">
        {#if indexing.running}<span class="spinner" style="width: 20px; height: 20px"></span>{/if}
        <span class="grow">
          {#if indexing.running}
            <strong>{t('app.countingTitle')}</strong> — {activeScanText()}
          {:else if indexing.summary}
            {scanSummaryText(indexing.summary)}
          {/if}
        </span>
        {#if indexing.running}
          <button class="btn btn-secondary btn-sm" onclick={() => go('settings')}>{t('app.countingOpen')}</button>
        {:else}
          <button class="btn btn-ghost btn-sm" onclick={dismissIndexing} aria-label={t('app.countingDismiss')}><Icon name="close" /></button>
        {/if}
      </div>
    {/if}

    {#if route !== 'cleanup'}{@render unfinishedStrip()}{/if}

    <main class="main">
      {#if route === 'home'}
        {#key homeVolume}
        <Library
          {backend}
          {overview}
          {dataVersion}
          startVolume={homeVolume}
          onOpenViewer={openViewer}
          onOpenWizard={openWizard}
          onAddPhotos={addPhotos}
          onDeletePhotos={(volumeId) => openCleanup(volumeId, 'unwanted')}
        />
        {/key}
      {:else if route === 'add' && backend}
        <AddPhotos {backend} volumes={overview?.volumes ?? []} {onChanged} onBack={() => go('home')} onDone={() => { dataVersion++; go('home'); }} />
      {:else if route === 'drives'}
        <Drives {backend} {overview} {settings} {lookedAt} onViewPhotos={(id) => { go('home'); homeVolume = id; }} onLook={() => lookForChanges(ownDrives())} onRefresh={onChanged} onOpenWizard={openWizard} onOpenCleanup={openCleanup} />
      {:else if route === 'cleanup' && backend}
        <Cleanup {backend} onDelete={askDelete} volumes={overview?.volumes ?? []} initialVolumeId={cleanupVolumeId} initialAction={cleanupAction} onBack={() => go(cleanupFrom)} onHome={() => go('start')} />
      {:else if route === 'help'}
        <Help {backend} {settings} />
      {:else if route === 'settings'}
        <SettingsPage {backend} initialTab={settingsStart} {settings} {overview} onChanged={onChanged} />
      {/if}
    </main>

    {#if route !== 'help'}
      <div class="help-bar">
        <button class="help-chip" onclick={() => go('help')}>{t('app.dontKnow')}</button>
      </div>
    {/if}
  </div>
  {/if}

  {#if wizardOpen}
    <IngestWizard
      {backend}
      volumeId={wizardVolumeId}
      resumeJobId={resumeJob?.job.id ?? null}
      volumes={overview?.volumes ?? []}
      {settings}
      bind:watching={wizardWatching}
      onDone={wizardDone}
    />
  {/if}

  {#if viewer}
    <Viewer
      {backend}
      items={viewer.items}
      startIndex={viewer.startIndex}
      contextLabel={viewer.contextLabel}
      {settings}
      onClose={() => (viewer = null)}
      onDelete={deleteFromViewer}
    />
  {/if}

  {#if deletion}
    {#key deletion.id}
      <DeleteFlow {backend} request={deletion.request} onClose={() => { deletion = null; dataVersion++; void refreshAll(); }} />
    {/key}
  {/if}

  <div class="toasts" aria-live="polite" aria-atomic="false">
    {#each toastState.items as item (item.id)}
      <div class="toast {item.kind}" role="status">
        <span class="grow">{item.message}</span>
        <button onclick={() => dismissToast(item.id)} aria-label={t('app.dismissToast')}><Icon name="close" /></button>
      </div>
    {/each}
  </div>
{/if}

<style>
  .boot, .boot-error { min-height: 100vh; display: flex; flex-direction: column; align-items: center; justify-content: center; padding: 24px; color: var(--muted); }
  .boot-error .card { max-width: 520px; text-align: center; }
  .topbar-right { gap: 4px; }
  .update-strip { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; width: calc(100% - 32px); max-width: 1124px; margin: 14px auto 0; padding: 12px 16px; background: var(--primary-soft); border: 1.5px solid var(--border-strong); border-radius: var(--radius-card); font-size: 17px; }
  @media (max-width: 1040px) {
    .topbar-right .nav-btn { padding: 10px 8px; font-size: 15px; }
  }
</style>
