<script lang="ts">
  import { onMount, onDestroy, untrack } from 'svelte';
  import { getBackend } from './lib/api';
  import type { Album, Backend, LibraryItem, LibraryOverview, PhotoFilter, Settings } from './lib/types';
  import Library from './lib/components/Library.svelte';
  import Viewer from './lib/components/Viewer.svelte';
  import IngestWizard from './lib/components/IngestWizard.svelte';
  import Drives from './lib/components/Drives.svelte';
  import Help from './lib/components/Help.svelte';
  import History from './lib/components/History.svelte';
  import SettingsPage from './lib/components/Settings.svelte';
  import { toastState, dismissToast, toast, errorMessage } from './lib/state/toasts.svelte';
  import { clearImageCache } from './lib/state/images';
  import { t, setLocale } from './lib/i18n.svelte';

  type Route = 'home' | 'drives' | 'help' | 'history' | 'settings';

  let backend = $state<Backend | null>(null);
  let bootError = $state<string | null>(null);
  let ready = $state(false);
  let route = $state<Route>('home');

  let overview = $state<LibraryOverview | null>(null);
  let albums = $state<Album[]>([]);
  let settings = $state<Settings | null>(null);

  let viewer = $state<{ items: LibraryItem[]; startIndex: number; contextLabel: string } | null>(null);
  let wizardOpen = $state(false);
  // null = open on the source step so the worker picks the card/drive for this import.
  let wizardVolumeId = $state<string | null>(null);
  let knownCards = $state<Set<string>>(new Set());
  let firstPoll = true;
  let pollTimer: ReturnType<typeof setInterval> | null = null;
  let polling = false;

  onMount(async () => {
    try {
      backend = await getBackend();
      await refreshAll();
      ready = true;
      pollTimer = setInterval(pollVolumes, 2000);
    } catch (e) {
      bootError = errorMessage(e);
    }
  });

  onDestroy(() => {
    if (pollTimer) clearInterval(pollTimer);
  });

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
    const [ov, al, st] = await Promise.all([backend.app_overview(), backend.albums(), backend.settings()]);
    overview = ov;
    albums = al;
    settings = st;
  }

  /** Called by children after an action changed data. */
  async function onChanged() {
    await refreshAll();
  }

  async function pollVolumes() {
    if (!backend || polling || wizardOpen) return;
    polling = true;
    try {
      // Re-enumerate mounted drives/cards first: in the desktop app app_overview
      // only reads the database, so without this a drive plugged in after start
      // (or a card) would never be noticed until "Opnieuw kijken".
      await backend.refresh_volumes();
      const ov = await backend.app_overview();
      overview = ov;
      const onlineCards = new Set(ov.volumes.filter((v) => v.looks_like_card && v.online).map((v) => v.volume.id));
      if (!firstPoll) {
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

  function go(r: Route) {
    route = r;
    window.scrollTo({ top: 0 });
  }

  /** Open the ingest wizard. `null` = let the worker choose the source drive right now. */
  function openWizard(volumeId: string | null) {
    wizardVolumeId = volumeId;
    wizardOpen = true;
  }

  async function wizardDone() {
    wizardOpen = false;
    wizardVolumeId = null;
    clearImageCache();
    try {
      await refreshAll();
      // Everything that was already connected is known now: don't auto-open for it.
      knownCards = new Set(
        (overview?.volumes ?? []).filter((v) => v.looks_like_card && v.online).map((v) => v.volume.id)
      );
      firstPoll = false;
    } catch (e) {
      toast(errorMessage(e), 'err');
    }
  }

  async function openViewer(photoId: number, filter: PhotoFilter, contextLabel: string) {
    if (!backend) return;
    try {
      // The whole filtered library is the viewer context (up to 2000 photos),
      // not just the page that is currently loaded in the grid.
      const ids = await backend.viewer_context(filter, 2000);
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
  <div class="app" inert={viewer || wizardOpen ? true : undefined} aria-hidden={viewer || wizardOpen ? 'true' : undefined}>
    <header class="topbar">
      <button class="brand" onclick={() => go('home')} aria-label={t('app.brandAria')}>
        <span class="brand-mark" aria-hidden="true">▣</span>
        <span>Kiekbuddy</span>
      </button>
      <nav class="nav" aria-label={t('app.nav.main')}>
        <button class="nav-btn" class:active={route === 'home'} aria-current={route === 'home' ? 'page' : undefined} onclick={() => go('home')}>{t('app.nav.photos')}</button>
        <button class="nav-btn" class:active={route === 'drives'} aria-current={route === 'drives' ? 'page' : undefined} onclick={() => go('drives')}>{t('app.nav.drives')}</button>
        <button class="nav-btn" class:active={route === 'help'} aria-current={route === 'help' ? 'page' : undefined} onclick={() => go('help')}>{t('app.nav.help')}</button>
      </nav>
      <div class="topbar-right">
        <button class="nav-btn" class:active={route === 'history'} aria-current={route === 'history' ? 'page' : undefined} onclick={() => go('history')} title={t('app.nav.history')}>📋 {t('app.nav.history')}</button>
        <button class="nav-btn" class:active={route === 'settings'} aria-current={route === 'settings' ? 'page' : undefined} onclick={() => go('settings')} title={t('app.nav.settingsTitle')}>
          ⚙ {t('app.nav.settings')}{#if overview && overview.open_questions > 0}<span class="badge warn" style="margin-left: 6px" title={t('app.nav.openQuestions')}>{overview.open_questions}</span>{/if}
        </button>
      </div>
    </header>

    <main class="main">
      {#if route === 'home'}
        <Library
          {backend}
          {overview}
          {albums}
          onOpenViewer={openViewer}
          onOpenWizard={openWizard}
          onRefresh={onChanged}
        />
      {:else if route === 'drives'}
        <Drives {backend} {overview} {settings} onRefresh={onChanged} onOpenWizard={openWizard} />
      {:else if route === 'help'}
        <Help {backend} {settings} />
      {:else if route === 'history'}
        <History {backend} />
      {:else if route === 'settings'}
        <SettingsPage {backend} {settings} {overview} onChanged={onChanged} />
      {/if}
    </main>

    <div class="help-bar">
      <button class="help-chip" onclick={() => go('help')}>{t('app.dontKnow')}</button>
    </div>
  </div>

  {#if wizardOpen}
    <IngestWizard
      {backend}
      volumeId={wizardVolumeId}
      volumes={overview?.volumes ?? []}
      {settings}
      {albums}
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
    />
  {/if}

  <div class="toasts" aria-live="polite" aria-atomic="false">
    {#each toastState.items as item (item.id)}
      <div class="toast {item.kind}" role="status">
        <span class="grow">{item.message}</span>
        <button onclick={() => dismissToast(item.id)} aria-label={t('app.dismissToast')}>×</button>
      </div>
    {/each}
  </div>
{/if}

<style>
  .boot, .boot-error { min-height: 100vh; display: flex; flex-direction: column; align-items: center; justify-content: center; padding: 24px; color: var(--muted); }
  .boot-error .card { max-width: 520px; text-align: center; }
  .topbar-right { gap: 4px; }
  @media (max-width: 1040px) {
    .topbar-right .nav-btn { padding: 10px 8px; font-size: 15px; }
  }
</style>
