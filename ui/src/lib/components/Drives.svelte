<script lang="ts">
  import type { Backend, ConnectedVolume, Drive, LibraryOverview, Settings } from '../types';
  import { formatGB, volumeDisplayName, volumeLabel, folderExample } from '../format';
  import { toast, errorMessage } from '../state/toasts.svelte';
  import { t, localeTag } from '../i18n.svelte';
  import Icon from './Icon.svelte';

  let {
    backend,
    overview,
    settings,
    lookedAt = null,
    onLook,
    onRefresh,
    onOpenWizard,
    onViewPhotos,
    onOpenCleanup = undefined,
  }: {
    backend: Backend;
    overview: LibraryOverview | null;
    settings: Settings | null;
    /** When was last looked for photos added outside Kiekbuddy. */
    lookedAt?: number | null;
    onLook: () => Promise<void> | void;
    onRefresh: () => Promise<void> | void;
    onOpenWizard: (volumeId: string) => void;
    /** Show the photos on this drive. */
    onViewPhotos: (volumeId: string) => void;
    onOpenCleanup?: (volumeId: string) => void;
  } = $props();

  let busy = $state<string | null>(null);
  let refreshing = $state(false);
  let destVol = $derived(overview?.volumes.find((v) => v.volume.id === settings?.destination_volume_id) ?? null);

  const time = $derived(
    lookedAt == null ? '' : new Date(lookedAt).toLocaleTimeString(localeTag(), { hour: '2-digit', minute: '2-digit' }),
  );
  /** Where on this drive Kiekbuddy looks for photos. */
  function watched(vol: ConnectedVolume): string {
    if (vol.looks_like_card) return '';
    if (!settings?.index_volumes.includes(vol.volume.id)) return t('drives.watchNot');
    const folders = settings.index_roots_by_volume[vol.volume.id] ?? [];
    if (folders.length === 0) return t('drives.watchWhole');
    return t('drives.watchFolders', { folders: folders.map((f) => f.split('/').join(' › ')).join(', ') });
  }

  function driveFor(vol: ConnectedVolume): Drive | undefined {
    return overview?.drives.find((d) => d.volume_id === vol.volume.id);
  }

  async function refreshNow() {
    refreshing = true;
    try {
      await backend.refresh_volumes();
      await onRefresh();
      await onLook();
      toast(t('drives.refreshed'), 'info', 2500);
    } catch (e) {
      toast(errorMessage(e), 'err');
    } finally {
      refreshing = false;
    }
  }

  async function eject(vol: ConnectedVolume) {
    busy = vol.volume.id;
    try {
      await backend.eject_volume(vol.volume.id);
      await onRefresh();
      const label = volumeDisplayName(vol.volume, t('common.driveFallback'));
      toast(
        vol.looks_like_card
          ? t('drives.ejectedCard', { name: label })
          : t('drives.ejectedDrive', { name: label }),
        'success'
      );
    } catch (e) {
      toast(errorMessage(e), 'err', 7000);
    } finally {
      busy = null;
    }
  }

</script>

<div class="page-head">
  <h1>{t('drives.title')}</h1>
  <button class="btn btn-secondary" disabled={refreshing} onclick={refreshNow}>
    {#if refreshing}<span class="spinner"></span>{/if}
    {t('drives.lookAgain')}
  </button>
</div>

<p class="muted" style="margin-top: 0">{[t('drives.keepsUp'), time && t('drives.lookedAt', { time })].filter(Boolean).join(' ')}</p>

{#if overview}
  <section class="stack" aria-label={t('drives.listAria')}>
    {#each overview.volumes as cv (cv.volume.id)}
      {@const d = driveFor(cv)}
      {@const name = volumeDisplayName(cv.volume, t('common.driveFallback'))}
      {@const lbl = volumeLabel(cv.volume)}
      {@const usedPct = cv.volume.capacity_bytes > 0 ? Math.min(100, Math.round(((cv.volume.capacity_bytes - cv.volume.free_bytes) / cv.volume.capacity_bytes) * 100)) : 0}
      <div class="drive-row" class:offline-row={!cv.online}>
        <div class="drive-key" class:offline={!cv.online} aria-hidden="true">{#if d}{d.key}{:else}<Icon name={cv.looks_like_card ? 'card' : 'drive'} size={24} />{/if}</div>
        <div>
          <div class="strong" style="font-size: 19px">{name}</div>
          <div class="small muted">
            {[lbl, cv.volume.last_letter ? t('drives.letter', { letter: cv.volume.last_letter }) : '', d?.physical_label ? t('drives.sticker', { label: d.physical_label }) : ''].filter(Boolean).join(' · ')}
          </div>
          {#if watched(cv)}<div class="small muted">{watched(cv)}</div>{/if}
        </div>
        <div class="hide-sm">
          {#if cv.volume.capacity_bytes > 0}
            <div class="small">{t('drives.freeOf', { free: formatGB(cv.volume.free_bytes), total: formatGB(cv.volume.capacity_bytes) })}</div>
            <div class="bar" aria-hidden="true"><span style={`width:${usedPct}%`}></span></div>
          {:else}
            <span class="small muted">{t('drives.sizeUnknown')}</span>
          {/if}
        </div>
        <div>
          {#if cv.online}
            <span class="badge success">{t('drives.connected')}</span>
          {:else}
            <span class="badge offline">{t('drives.notConnected')}</span>
          {/if}
          {#if cv.looks_like_card}
            <span class="badge neutral" style="margin-left: 6px">{t('drives.cardBadge')}</span>
          {/if}
        </div>
        <div class="row gap-sm" style="justify-content:flex-end">
          {#if cv.online && cv.looks_like_card}
            <button class="btn btn-primary btn-sm" onclick={() => onOpenWizard(cv.volume.id)}>{t('drives.getFromCard')}</button>
          {/if}
          {#if !cv.looks_like_card && settings?.index_volumes.includes(cv.volume.id)}
            <button class="btn btn-primary btn-sm" onclick={() => onViewPhotos(cv.volume.id)}>{t('drives.viewPhotos')}</button>
          {/if}
          {#if cv.online && onOpenCleanup}
            <button class="btn btn-secondary btn-sm" onclick={() => onOpenCleanup?.(cv.volume.id)}>{t('drives.freeUpSpace')}</button>
          {/if}
          {#if cv.online && cv.volume.is_removable}
            <button class="btn btn-secondary btn-sm" disabled={busy === cv.volume.id} onclick={() => eject(cv)}>
              {#if busy === cv.volume.id}<span class="spinner"></span>{:else}{t('drives.eject')}{/if}
            </button>
          {/if}
          {#if !cv.online}
            <span class="small muted">{t('drives.connectToView')}</span>
          {/if}
        </div>
      </div>
    {/each}
  </section>

  <section class="card" style="margin-top: 28px" aria-label={t('drives.destAria')}>
    <h2>{t('drives.destTitle')}</h2>
    {#if destVol}
      <p style="margin: 0">
        <strong>{volumeDisplayName(destVol.volume, t('common.driveFallback'))}</strong>{#if destVol.volume.last_letter} ({destVol.volume.last_letter}:){/if}
        {#if destVol.online}
          <span class="badge success" style="margin-left: 8px">{t('common.connectedLower')}</span>
        {:else}
          <span class="badge offline" style="margin-left: 8px">{t('common.notConnectedLower')}</span>
        {/if}
      </p>
      <p class="small muted" style="margin: 6px 0 0">{t('drives.destNotePrefix')} <code>{folderExample(settings)}</code>{t('drives.destNoteSuffix')} <strong>{t('drives.settingsPath')}</strong>.</p>
    {:else}
      <p class="small muted" style="margin: 0">{t('drives.destWarnNone')}</p>
    {/if}
  </section>
{/if}

<style>
  .drive-row.offline-row { background: var(--surface-2); border-style: dashed; }
  .table-wrap { overflow-x: auto; }
  .plan-table { width: 100%; border-collapse: collapse; font-size: 16px; }
  .plan-table th { text-align: left; color: var(--muted); font-weight: 600; font-size: 14px; padding: 8px 10px; border-bottom: 1px solid var(--border); white-space: nowrap; }
  .plan-table td { padding: 10px; border-bottom: 1px solid var(--border); vertical-align: middle; }
  .plan-table tr:last-child td { border-bottom: none; }
</style>
