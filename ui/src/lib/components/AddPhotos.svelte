<script lang="ts">
  import Icon from './Icon.svelte';
  // One screen to bring an existing collection in: where are the photos, all of
  // it or some folders, done. Nothing on the drive is changed.
  import { onMount } from 'svelte';
  import type { Backend, ConnectedVolume } from '../types';
  import FolderTree from './FolderTree.svelte';
  import { t } from '../i18n.svelte';
  import { errorMessage } from '../state/toasts.svelte';
  import { indexing, startIndexing } from '../state/indexing.svelte';
  import { photoCount, volumeDisplayName } from '../format';

  let {
    backend,
    volumes,
    onChanged,
    onBack,
    onDone,
  }: {
    backend: Backend;
    volumes: ConnectedVolume[];
    onChanged: () => Promise<void> | void;
    onBack: () => void;
    onDone: () => void;
  } = $props();

  // Cards are saved with "Save photos from a memory card", not added here.
  const drives = $derived(volumes.filter((v) => v.online && !v.looks_like_card));
  let pictures = $state<[string, string] | null>(null);
  let drive = $state<ConnectedVolume | null>(null);
  let whole = $state(true);
  let folders = $state<string[]>([]);
  let phase = $state<'choose' | 'counting' | 'done'>('choose');
  let found = $state(0);
  let failure = $state<string | null>(null);

  onMount(() => {
    backend.pictures_folder().then((p) => (pictures = p)).catch(() => {});
  });

  const name = (v: ConnectedVolume) => volumeDisplayName(v.volume, t('common.driveFallback'));
  const counting = $derived(indexing.items.find((x) => x.status === 'counting'));

  /** `rels` empty = the whole drive. */
  async function add(volumeId: string, rels: string[]) {
    if (indexing.running) return;
    failure = null;
    phase = 'counting';
    try {
      const settings = await backend.settings();
      const known = settings.index_volumes.includes(volumeId);
      const before = settings.index_roots_by_volume[volumeId] ?? [];
      const roots = { ...settings.index_roots_by_volume };
      // Adding never narrows what was already in the library.
      if (rels.length === 0 || (known && before.length === 0)) delete roots[volumeId];
      else roots[volumeId] = [...new Set([...before, ...rels])];
      await backend.save_settings({
        ...settings,
        index_volumes: known ? settings.index_volumes : [...settings.index_volumes, volumeId],
        index_roots_by_volume: roots,
      });
      const volume = volumes.find((v) => v.volume.id === volumeId);
      const summary = await startIndexing(
        backend,
        [{ id: volumeId, name: volume ? name(volume) : t('common.driveFallback'), scope: '' }],
        onChanged,
      );
      if (summary.failed) throw new Error(indexing.items.find((x) => x.status === 'failed')?.error);
      found = summary.total;
      phase = 'done';
    } catch (e) {
      failure = errorMessage(e);
      phase = 'choose';
    }
  }
</script>

<div class="add-photos">
  {#if phase === 'choose'}
    <button type="button" class="back-link" onclick={() => (drive ? (drive = null) : onBack())}><Icon name="back" /> {t('cleanup.back')}</button>
    <h1>{t('add.title')}</h1>
    <p class="muted">{t('library.addPhotosNote')}</p>
    {#if failure}<div class="callout err" role="alert">{failure}</div>{/if}
    {#if !drive}
      <div class="stack">
        {#if pictures}
          {@const [id, rel] = pictures}
          <button type="button" class="btn btn-primary btn-lg" disabled={indexing.running} onclick={() => add(id, [rel])}>{t('add.pictures')}</button>
        {/if}
        {#each drives as v (v.volume.id)}
          <button type="button" class="btn btn-secondary btn-lg" onclick={() => { drive = v; whole = false; folders = []; }}>{name(v)}</button>
        {/each}
      </div>
      <p class="small muted">{t('add.cardNote')}</p>
    {:else}
      <h2>{name(drive)}</h2>
      <div class="row wrap">
        <button type="button" class="chip" class:active={!whole} aria-pressed={!whole} onclick={() => (whole = false)}>{t('add.someFolders')}</button>
        <button type="button" class="chip" class:active={whole} aria-pressed={whole} onclick={() => (whole = true)}>{t('add.wholeDrive')}</button>
      </div>
      {#if !whole}
        <FolderTree {backend} volumeId={drive.volume.id} roots={folders} onchange={(r) => (folders = r)} />
      {/if}
      <div style="margin-top: 20px">
        <button type="button" class="btn btn-primary btn-lg" disabled={indexing.running || (!whole && folders.length === 0)} onclick={() => add(drive!.volume.id, whole ? [] : folders)}>{t('add.confirm')}</button>
      </div>
    {/if}
  {:else if phase === 'counting'}
    <div class="empty" role="status">
      <span class="spinner"></span>
      <h2>{t('add.looking')}</h2>
      <p>{counting && counting.seen > 0 ? photoCount(counting.seen) : ''}</p>
      {#if counting && counting.seen > 0}
        <button type="button" class="btn btn-secondary btn-lg" onclick={onDone}>{t('add.lookNow')}</button>
      {/if}
    </div>
  {:else}
    <div class="empty" role="status">
      <h2>{found > 0 ? t('add.found', { count: photoCount(found) }) : t('add.nothing')}</h2>
      {#if found > 0}
        <button type="button" class="btn btn-primary btn-lg" onclick={onDone}>{t('start.lookTitle')}</button>
      {:else}
        <button type="button" class="btn btn-primary btn-lg" onclick={() => { drive = null; phase = 'choose'; }}>{t('add.elsewhere')}</button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .add-photos { max-width: 720px; margin: 0 auto; }
  .stack { display: flex; flex-direction: column; gap: 10px; margin: 18px 0; }
</style>
