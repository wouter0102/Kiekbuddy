<script lang="ts">
  import { enterDialog, trapTabKey } from '../a11y';
  import type { Backend, CleanupCheck, CleanupPhoto, ConnectedVolume, DuplicateGroup, PhotoFilter } from '../types';
  import CardThumb from './CardThumb.svelte';
  import PhotoThumb from './PhotoThumb.svelte';
  import AppIcon from './AppIcon.svelte';
  import { t, localizeError } from '../i18n.svelte';
  import { errorMessage } from '../state/toasts.svelte';

  let {
    backend,
    volumes = [],
    initialVolumeId = null,
    onBack,
  }: {
    backend: Backend;
    volumes?: ConnectedVolume[];
    initialVolumeId?: string | null;
    onBack: () => void;
  } = $props();

  type Step = 'hub' | 'select' | 'review' | 'working' | 'done' | 'duplicates' | 'folder';
  let step = $state<Step>('hub');
  let volumeId = $state<string | null>(initialVolumeId);
  let driveAction = $state<'remove' | 'duplicates'>('remove');
  let photos = $state<CleanupPhoto[]>([]);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let selected = $state<Set<string>>(new Set());
  let checks = $state<CleanupCheck[]>([]);
  let verifyBusy = $state(false);
  let verifyDone = $state(false);
  let search = $state('');
  let filterDate = $state('');
  let showOnly = $state<'all' | 'selected' | 'unselected'>('all');
  let report = $state<{ removed: string[]; kept: CleanupCheck[] } | null>(null);
  let dupGroups = $state<DuplicateGroup[]>([]);
  let dupKeep = $state<Record<string, string>>({});
  let dupIncluded = $state<Set<string>>(new Set());
  let folderGroup = $state<string | null>(null);
  let folderCopy = $state<string | null>(null);
  let dupInfo = $state<string | null>(null);
  let previewPhoto = $state<CleanupPhoto | null>(null);
  let previewSrc = $state<string | null>(null);
  let previewLoading = $state(false);
  let previewError = $state<string | null>(null);
  let workLabel = $state('');
  let loadedVolumeId = $state<string | null>(null);
  let loadedDupVolumeId = $state<string | null>(null);

  const online = $derived(volumes.filter((v) => v.online));
  const volume = $derived(volumes.find((v) => v.volume.id === volumeId) ?? null);
  const volumeName = $derived(volume ? (volume.volume.worker_name ?? volume.volume.label ?? volume.volume.id) : '');
  const isCard = $derived(!!volume && volume.looks_like_card);
  const isDrive = $derived(!!volume && !isCard);

  function takenDate(p: CleanupPhoto): string {
    return (p.taken_local ?? '').slice(0, 10);
  }
  const dates = $derived([...new Set(photos.map(takenDate).filter(Boolean))].sort().reverse());
  const visible = $derived.by(() => {
    let list = photos;
    const q = search.trim().toLowerCase();
    if (q) list = list.filter((p) => p.filename.toLowerCase().includes(q) || (p.taken_local ?? '').toLowerCase().includes(q));
    if (filterDate) list = list.filter((p) => takenDate(p) === filterDate);
    if (showOnly === 'selected') list = list.filter((p) => selected.has(p.rel_path));
    if (showOnly === 'unselected') list = list.filter((p) => !selected.has(p.rel_path));
    return list;
  });
  const selectedCount = $derived(selected.size);
  const stayCount = $derived(photos.length - selected.size);
  const eligibleCount = $derived(checks.filter((c) => c.ok).length);

  async function loadPhotos() {
    if (!volumeId) return;
    if (loadedVolumeId === volumeId && photos.length > 0) return;
    loading = true;
    error = null;
    const id = volumeId;
    photos = [];
    try {
      const found = await backend.cleanup_scan(id);
      if (id !== volumeId) return;
      photos = found;
      loadedVolumeId = id;
    } catch (e) {
      if (id === volumeId) error = errorMessage(e);
    } finally {
      if (id === volumeId) loading = false;
    }
  }
  async function startSelect(id: string, action: 'remove' | 'duplicates' = 'remove') {
    const sameRemoval = action === 'remove' && loadedVolumeId === id && volumeId === id && photos.length > 0;
    const sameDuplicates = action === 'duplicates' && loadedDupVolumeId === id && volumeId === id && dupGroups.length > 0;
    volumeId = id;
    driveAction = action;
    step = action === 'duplicates' ? 'duplicates' : 'select';
    if (action === 'duplicates') {
      if (!sameDuplicates) {
        dupInfo = null;
        loadedDupVolumeId = null;
        await loadDuplicates();
      } else {
        // Returning to the same drive keeps the earlier choices.
      }
    } else {
      if (!sameRemoval) {
        selected = new Set();
        checks = [];
        report = null;
        dupInfo = null;
        loadedVolumeId = null;
        await loadPhotos();
      } else {
        // Returning to the same drive keeps the photos and ticked selection.
      }
    }
  }
  async function loadDuplicates() {
    if (!volumeId) return;
    loading = true;
    error = null;
    const id = volumeId;
    dupGroups = [];
    try {
      const found = await backend.duplicates_scan(id);
      if (id !== volumeId) return;
      dupGroups = found;
      loadedDupVolumeId = id;
      const keep: Record<string, string> = {};
      const inc = new Set<string>();
      for (const g of dupGroups) {
        const sorted = [...g.copies].sort((a, b) => (a.taken_local ?? '').localeCompare(b.taken_local ?? '') || a.rel_path.localeCompare(b.rel_path));
        keep[g.hash] = sorted[0]?.rel_path ?? '';
        inc.add(g.hash);
      }
      dupKeep = keep;
      dupIncluded = inc;
    } catch (e) {
      if (id === volumeId) error = errorMessage(e);
    } finally {
      if (id === volumeId) loading = false;
    }
  }
  async function onHubContinue() {
    if (!volumeId) return;
    if (isCard || driveAction === 'remove') await startSelect(volumeId, 'remove');
    else await startSelect(volumeId, 'duplicates');
  }
  function toggle(rel: string) {
    const next = new Set(selected);
    if (next.has(rel)) next.delete(rel); else next.add(rel);
    selected = next;
  }
  function toggleAllVisible() {
    const next = new Set(selected);
    const allSelected = visible.length > 0 && visible.every((p) => next.has(p.rel_path));
    for (const p of visible) {
      if (allSelected) next.delete(p.rel_path); else next.add(p.rel_path);
    }
    selected = next;
  }
  async function openReview() {
    if (!volumeId || selected.size === 0) return;
    step = 'review';
    verifyBusy = true;
    verifyDone = false;
    checks = [];
    error = null;
    try {
      checks = await backend.cleanup_verify(volumeId, [...selected]);
    } catch (e) {
      error = errorMessage(e);
    } finally {
      verifyBusy = false;
      verifyDone = true;
    }
  }
  async function confirmRemove() {
    if (!volumeId) return;
    step = 'working';
    workLabel = driveAction === 'duplicates' ? t('cleanup.workingDup') : t('cleanup.workingRemove');
    error = null;
    try {
      if (driveAction === 'duplicates') {
        let removed: string[] = [];
        let kept: CleanupCheck[] = [];
        for (const g of dupGroups) {
          if (!dupIncluded.has(g.hash)) continue;
          const keepRel = dupKeep[g.hash];
          const removeRels = g.copies.map((c) => c.rel_path).filter((r) => r !== keepRel);
          if (!keepRel || removeRels.length === 0) continue;
          const r = await backend.duplicates_remove(volumeId, keepRel, removeRels);
          removed.push(...r.removed);
          kept.push(...r.kept);
        }
        report = { removed, kept };
      } else {
        report = await backend.cleanup_remove(volumeId, [...selected]);
      }
    } catch (e) {
      error = errorMessage(e);
      step = 'review';
      return;
    } finally {
      loadedVolumeId = null;
      loadedDupVolumeId = null;
    }
    step = 'done';
  }
  async function renameExtra(g: DuplicateGroup) {
    if (!volumeId) return;
    const keepRel = dupKeep[g.hash] ?? '';
    const extra = g.copies.find((c) => c.rel_path !== keepRel) ?? g.copies[1] ?? g.copies[0];
    if (!extra) return;
    const base = extra.filename.replace(/\.[^.]+$/, '');
    const ext = extra.filename.match(/\.[^.]+$/)?.[0] ?? '';
    try {
      const newRel = await backend.duplicates_rename(volumeId, extra.rel_path, `${base} (copy)${ext}`, g.copies.map((c) => c.rel_path));
      dupInfo = t('cleanup.dupRenamed', { name: newRel.split('/').pop() ?? newRel });
      // Drop only this group, so the other choices stay as they are.
      dupGroups = dupGroups.filter((x) => x.hash !== g.hash);
      loadedVolumeId = null;
    } catch (e) {
      error = errorMessage(e);
    }
  }
  async function openPreview(p: CleanupPhoto) {
    previewPhoto = p;
    previewSrc = null;
    previewError = null;
    previewLoading = true;
    try {
      previewSrc = p.photo_id != null
        ? await backend.photo_image(p.photo_id, 'preview')
        : await backend.card_photo(volumeId ?? '', p.rel_path);
    } catch (e) {
      previewError = errorMessage(e);
    } finally {
      previewLoading = false;
    }
  }
  /** Move focus into the preview, keep it there and give it back afterwards. */
  function previewDialog(node: HTMLElement) {
    const restore = enterDialog(node);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') { e.preventDefault(); closePreview(); }
      else if (e.key === 'Tab') trapTabKey(e, node);
    };
    node.addEventListener('keydown', onKey);
    return { destroy() { node.removeEventListener('keydown', onKey); restore?.(); } };
  }
  function closePreview() { previewPhoto = null; previewSrc = null; previewError = null; previewLoading = false; }
  function openFolder(groupHash: string, rel: string) {
    folderGroup = groupHash;
    folderCopy = rel;
    step = 'folder';
  }
  const folderGroupObj = $derived(dupGroups.find((g) => g.hash === folderGroup) ?? null);
  const folderDir = $derived(folderGroupObj && folderCopy ? folderCopy.split('/').slice(0, -1).join('/') : '');
  $effect(() => {
    if (volumeId && step === 'hub' && initialVolumeId) {
      // keep hub with preselected drive; no automatic action
    }
  });
</script>

<div class="screen cleanup-screen">
  <header class="topbar">
    <button type="button" class="brand" onclick={onBack} aria-label="Kiekbuddy"><span class="brand-mark" aria-hidden="true">▣</span><span>Kiekbuddy</span></button>
    <div class="topbar-right"></div>
  </header>

  <main class="main" style="max-width: 1140px">
    {#if error}<div class="callout err" role="alert" style="margin-bottom: 16px">{error}</div>{/if}

    {#if step === 'hub'}
      <div class="start-kicker">{t('cleanup.kicker')}</div>
      <h1 style="font-size: 38px">{t('cleanup.hubTitle')}</h1>
      <p class="muted">{t('cleanup.hubSub')}</p>
      <h3 style="margin-top: 26px">{t('cleanup.chooseDevice')}</h3>
      <div class="cleanup-grid2">
        {#each online as v (v.volume.id)}
          {@const name = v.volume.worker_name ?? v.volume.label ?? v.volume.id}
          <button type="button" class="cleanup-card" class:selected={volumeId === v.volume.id} onclick={() => { volumeId = v.volume.id; }}>
            {#if volumeId === v.volume.id}<span class="cleanup-check" aria-hidden="true">✓</span>{/if}
            <span class="cleanup-icon" aria-hidden="true"><AppIcon name={v.looks_like_card ? 'card' : 'drive'} size={28} /></span>
            <span class="grow">
              <strong>{name}</strong>
              <span class="small muted">{v.volume.label}{#if v.volume.last_letter} · {v.volume.last_letter}:{/if}</span>
              <span class="small strong" style="display:block">{v.looks_like_card ? t('cleanup.kindCard') : t('cleanup.kindDrive')}</span>
            </span>
          </button>
        {/each}
      </div>
      {#if online.length === 0}<div class="callout warn">{t('cleanup.noDrives')}</div>{/if}
      {#if volume && !isCard}
        <h3 style="margin-top: 26px">{t('cleanup.chooseAction')}</h3>
        <div class="cleanup-grid2">
          <button type="button" class="cleanup-card" class:selected={driveAction === 'remove'} onclick={() => (driveAction = 'remove')}>
            {#if driveAction === 'remove'}<span class="cleanup-check" aria-hidden="true">✓</span>{/if}
            <span class="cleanup-icon" aria-hidden="true">☑</span>
            <span class="grow"><strong>{t('cleanup.actionRemove')}</strong><span class="small muted">{t('cleanup.actionRemoveSub')}</span></span>
          </button>
          <button type="button" class="cleanup-card" class:selected={driveAction === 'duplicates'} onclick={() => (driveAction = 'duplicates')}>
            {#if driveAction === 'duplicates'}<span class="cleanup-check" aria-hidden="true">✓</span>{/if}
            <span class="cleanup-icon" aria-hidden="true">⧉</span>
            <span class="grow"><strong>{t('cleanup.actionDup')}</strong><span class="small muted">{t('cleanup.actionDupSub')}</span></span>
          </button>
        </div>
        {#if driveAction === 'remove'}<div class="callout warn" style="margin-top: 14px">{t('cleanup.libraryDriveWarn')}</div>{/if}
      {/if}
      <div class="callout info" style="margin-top: 18px">{t('cleanup.hubSafety')}</div>
      <div class="row wrap" style="margin-top: 20px">
        <button type="button" class="btn btn-secondary" onclick={onBack}>{t('common.cancel')}</button>
        <span class="push grow"></span>
        <button type="button" class="btn btn-primary btn-lg" disabled={!volumeId} onclick={onHubContinue}>{t('common.next')}</button>
      </div>

    {:else if step === 'select'}
      <button type="button" class="back-link" onclick={() => (step = 'hub')}>← {t('cleanup.back')}</button>
      <h1>{t('cleanup.selectTitle')}</h1>
      <p class="muted">{isCard ? t('cleanup.selectSubCard') : t('cleanup.selectSubDrive')}</p>
      {#if loading}<div class="empty"><span class="spinner"></span></div>
      {:else}
        <div class="cleanup-filters card card-flat">
          <label class="field"><span class="small muted">{t('cleanup.searchLabel')}</span>
            <input class="input" type="search" placeholder={t('cleanup.searchPlaceholder')} bind:value={search} />
          </label>
          <label class="field"><span class="small muted">{t('cleanup.dateLabel')}</span>
            <select class="select" bind:value={filterDate}>
              <option value="">{t('cleanup.allDates')}</option>
              {#each dates as d (d)}<option value={d}>{d}</option>{/each}
            </select>
          </label>
          <label class="field"><span class="small muted">{t('cleanup.showLabel')}</span>
            <select class="select" bind:value={showOnly}>
              <option value="all">{t('cleanup.showAll')}</option>
              <option value="selected">{t('cleanup.showSelected')}</option>
              <option value="unselected">{t('cleanup.showUnselected')}</option>
            </select>
          </label>
          <span class="small muted" style="padding-bottom: 12px">{t('cleanup.showing', { n: visible.length, total: photos.length })}</span>
        </div>
        <div class="row between wrap" style="margin: 16px 0 10px">
          <span class="small muted">✓ = {t('cleanup.legendSelected')}</span>
          <button type="button" class="btn btn-secondary btn-sm" disabled={visible.length === 0} onclick={toggleAllVisible}>
            {visible.length > 0 && visible.every((p) => selected.has(p.rel_path)) ? t('cleanup.unselectShown') : t('cleanup.selectShown')}
          </button>
        </div>
        {#if photos.length === 0 && error}
          <div class="empty"><button type="button" class="btn btn-primary" onclick={loadPhotos}>{t('common.retry')}</button></div>
        {:else if photos.length === 0}
          <div class="empty"><h3>{t('cleanup.empty')}</h3></div>
        {:else if visible.length === 0}
          <div class="empty"><h3>{t('cleanup.emptyFilter')}</h3><button type="button" class="btn btn-secondary" onclick={() => { search = ''; filterDate = ''; showOnly = 'all'; }}>{t('cleanup.clearFilters')}</button></div>
        {:else}
          <div class="cleanup-photo-grid">
            {#each visible as p (p.rel_path)}
              {@const on = selected.has(p.rel_path)}
              <div class="cleanup-tile" class:selected={on}>
                <button type="button" class="cleanup-tile-select" aria-pressed={on} aria-label="{p.filename} — {on ? t('cleanup.tileRemove') : t('cleanup.tileStay')}" onclick={() => toggle(p.rel_path)}>
                  <span class="cleanup-tile-img">{#if p.photo_id != null}<PhotoThumb backend={backend} photoId={p.photo_id} tier="thumb" alt={p.filename} ext={p.ext} />{:else}<CardThumb backend={backend} volumeId={volumeId ?? ''} relPath={p.rel_path} alt="" video={['mp4','mov','m4v','webm','avi','mkv'].includes(p.ext.toLowerCase())} />{/if}</span>
                  <span class="cleanup-tile-check" aria-hidden="true">✓</span>
                  {#if on}<span class="cleanup-tile-tag">{t('cleanup.tileRemoveTag')}</span>{/if}
                  <span class="cleanup-tile-name">{p.filename}</span>
                </button>
                <button type="button" class="cleanup-tile-zoom" onclick={() => openPreview(p)} aria-label="{t('cleanup.previewAria')} {p.filename}" title="{t('cleanup.previewAria')}">🔍</button>
              </div>
            {/each}
          </div>
        {/if}
        <div class="cleanup-footer">
          <span class="grow"><strong>{t('cleanup.selectedCount', { n: selectedCount })}</strong> · {t('cleanup.stayCount', { n: stayCount })}</span>
          <span class="grow"></span>
          <button type="button" class="btn btn-primary" disabled={selectedCount === 0} onclick={openReview}>{t('cleanup.reviewBtn', { n: selectedCount })}</button>
        </div>
      {/if}

    {:else if step === 'review'}
      <button type="button" class="back-link" onclick={() => (step = 'select')}>← {t('cleanup.back')}</button>
      <h1>{t('cleanup.reviewTitle')}</h1>
      <p class="muted"><strong>{isDrive ? t('cleanup.reviewLineDrive', { n: selectedCount }) : t('cleanup.reviewLine', { n: selectedCount })}</strong> {isDrive ? t('cleanup.reviewStayDrive', { n: stayCount }) : t('cleanup.reviewStay', { n: stayCount })}</p>
      {#if verifyBusy}
        <div class="card card-flat cleanup-verify"><span class="spinner"></span> <span>{t('cleanup.checking')}</span></div>
      {:else if verifyDone}
        <div class="cleanup-checks card card-flat">
          {#each checks as c (c.rel_path)}
            {@const photo = photos.find((p) => p.rel_path === c.rel_path)}
            <div class="row" style="gap: 8px;padding: 6px 0;align-items:center">
              <span class={c.ok ? 'strong' : 'muted'} style={c.ok ? 'color: var(--success)' : ''}>{c.ok ? '✓' : '✕'}</span>
              <span class="grow">{c.filename}</span>
              <span class="small muted">{c.ok ? t('cleanup.checkOk') : t('cleanup.checkKept')}</span>
              {#if photo}<button type="button" class="btn btn-ghost btn-sm" onclick={() => openPreview(photo)}>{t('cleanup.previewAria')}</button>{/if}
            </div>
          {/each}
          <p class="small muted" style="margin: 10px 0 0">{t('cleanup.verifyNote')}</p>
        </div>
        <div class="summary-box" style="display:flex;gap:0;background:var(--surface-2);border:1px solid var(--border);border-radius:16px;padding:16px 0;margin:18px 0">
          <div style="flex:1;padding:4px 20px;border-right:1px solid var(--border)"><div style="font-size:30px;font-weight:800;color:var(--danger)">{eligibleCount}</div><div class="small muted">{isDrive ? t('cleanup.removeTheseDrive') : t('cleanup.removeThese')}</div></div>
          <div style="flex:1;padding:4px 20px;border-right:1px solid var(--border)"><div style="font-size:30px;font-weight:800;color:var(--primary)">{stayCount}</div><div class="small muted">{isDrive ? t('cleanup.stayTheseDrive') : t('cleanup.stayThese')}</div></div>
          <div style="flex:1;padding:4px 20px"><div style="font-size:30px;font-weight:800;color:var(--success)">{eligibleCount}</div><div class="small muted">{t('cleanup.savedCopies')}</div></div>
        </div>
        <div class="callout info">{t('cleanup.confirmNote')}</div>
        <div class="row wrap" style="margin-top: 20px">
          <button type="button" class="btn btn-primary btn-lg" onclick={() => { selected = new Set(); step = 'hub'; }}>{isDrive ? t('cleanup.keepSafeDrive') : t('cleanup.keepSafe')}</button>
          <span class="grow"></span>
          <button type="button" class="btn btn-danger" disabled={eligibleCount === 0} onclick={confirmRemove}>{isDrive ? t('cleanup.removeBtnDrive', { n: eligibleCount }) : t('cleanup.removeBtn', { n: eligibleCount })}</button>
        </div>
      {/if}

    {:else if step === 'working'}
      <div class="center" style="padding: 50px 0">
        <span class="spinner" style="width: 34px; height: 34px"></span>
        <h2 style="margin-top: 16px">{workLabel}</h2>
        <p class="muted">{t('cleanup.keepConnected')}</p>
      </div>

    {:else if step === 'done'}
      {@const removed = report?.removed.length ?? 0}
      {@const kept = report?.kept.length ?? 0}
      <div class="cleanup-done-mark" aria-hidden="true">✓</div>
      <h1>{driveAction === 'duplicates' ? t('cleanup.doneDupTitle', { n: removed }) : isDrive ? t('cleanup.doneTitleDrive', { n: removed }) : t('cleanup.doneTitle', { n: removed })}</h1>
      <p class="lead" style="font-size: 20px;font-weight: 700">{driveAction === 'duplicates' ? t('cleanup.doneDupLead') : isDrive ? t('cleanup.doneLeadDrive', { n: photos.length - removed }) : t('cleanup.doneLead', { n: photos.length - removed })}</p>
      <div class="callout ok" style="margin: 18px 0">{t('cleanup.doneCheck', { removed, kept })}</div>
      {#if isCard}<div class="callout info"><strong>{t('cleanup.cameraSafeTitle')}</strong><br><span class="small">{t('cleanup.cameraSafeBody')}</span></div>{/if}
      <div class="row wrap" style="margin-top: 20px">
        <button type="button" class="btn btn-secondary" onclick={onBack}>{t('cleanup.backHome')}</button>
      </div>

    {:else if step === 'duplicates'}
      <button type="button" class="back-link" onclick={() => (step = 'hub')}>← {t('cleanup.back')}</button>
      <div class="start-kicker">{t('cleanup.dupKicker')}</div>
      <h1>{loading ? t('cleanup.scanningDup') : error && dupGroups.length === 0 ? t('cleanup.dupFailed') : dupGroups.length === 0 ? t('cleanup.noDup') : t('cleanup.dupFound', { n: dupGroups.reduce((s, g) => s + g.copies.length - 1, 0) })}</h1>
      {#if dupInfo}<div class="callout info" style="margin-bottom: 12px">{dupInfo}</div>{/if}
      {#if loading}<div class="empty"><span class="spinner"></span></div>
      {:else if error && dupGroups.length === 0}
        <div class="empty"><button type="button" class="btn btn-primary" onclick={loadDuplicates}>{t('common.retry')}</button></div>
      {:else if dupGroups.length > 0}
        <p class="muted">{t('cleanup.dupIntro')}</p>
        <div class="stack" style="margin-top: 18px">
          {#each dupGroups as g (g.hash)}
            {@const keepRel = dupKeep[g.hash] ?? ''}
            {@const inc = dupIncluded.has(g.hash)}
            <div class="card" style="padding: 18px">
              <div class="row between wrap">
                <strong>{t('cleanup.dupSamePhoto')} · {g.copies[0]?.taken_local?.slice(0, 10) ?? t('common.unknownDate')}</strong>
                <div class="row wrap">
                  <label class="row small"><input type="checkbox" checked={inc} onchange={(e) => { const next = new Set(dupIncluded); if (e.currentTarget.checked) next.add(g.hash); else next.delete(g.hash); dupIncluded = next; }} /> {t('cleanup.dupRemoveExtra')}</label>
                  <button type="button" class="btn btn-secondary btn-sm" onclick={() => renameExtra(g)}>{t('cleanup.dupKeepBoth')}</button>
                </div>
              </div>
              <div class="cleanup-grid2" style="margin-top: 12px">
                {#each g.copies as c (c.rel_path)}
                  {@const kept = c.rel_path === keepRel}
                  {@const willRemove = inc && !kept}
                  <div class="cleanup-card dup-card" class:selected={kept}>
                    <div class="cleanup-dup-thumb"><CardThumb backend={backend} volumeId={volumeId ?? ''} relPath={c.rel_path} alt="" /></div>
                    <div class="grow">
                      <strong>{c.filename}</strong>
                      <div class="small muted">{Math.round(c.size_bytes / 1024 / 10) / 100} MB · {c.taken_local?.slice(0, 10) ?? t('common.unknownDate')}</div>
                      <div class="small muted">{c.rel_path.split('/').slice(0, -1).join('/')}</div>
                      <div class="row wrap" style="margin-top: 8px">
                        <span class="badge {kept ? 'success' : willRemove ? 'warn' : 'neutral'}">{kept ? t('cleanup.dupStays') : willRemove ? t('cleanup.dupWillRemove') : t('cleanup.dupBothStay')}</span>
                        {#if !kept}<button type="button" class="btn btn-secondary btn-sm" onclick={() => (dupKeep = { ...dupKeep, [g.hash]: c.rel_path })}>{t('cleanup.dupKeepThis')}</button>{/if}
                        <button type="button" class="btn btn-ghost btn-sm" onclick={() => openFolder(g.hash, c.rel_path)}>{t('cleanup.showFolder')}</button>
                      </div>
                    </div>
                  </div>
                {/each}
              </div>
            </div>
          {/each}
        </div>
        <div class="row wrap" style="margin-top: 20px">
          <span class="grow"></span>
          <button type="button" class="btn btn-danger" disabled={dupIncluded.size === 0} onclick={confirmRemove}>{t('cleanup.dupRemoveBtn', { n: [...dupIncluded].reduce((s, h) => s + Math.max(0, (dupGroups.find((g) => g.hash === h)?.copies.length ?? 1) - 1), 0) })}</button>
        </div>
      {/if}

    {:else if step === 'folder' && folderGroupObj}
      <button type="button" class="back-link" onclick={() => (step = 'duplicates')}>← {t('cleanup.backDup')}</button>
      <div class="start-kicker">{t('cleanup.folderOn', { drive: volumeName })}</div>
      <h1 style="word-break: break-word">{folderDir}</h1>
      <p class="muted">{t('cleanup.folderIntro')}</p>
      <div class="card card-flat" style="padding: 18px">
        <div class="small muted" style="margin-bottom: 12px">{volumeName} › {folderDir.split('/').join(' › ')}</div>
        {#each folderGroupObj.copies as c (c.rel_path)}
          {@const kept = c.rel_path === (dupKeep[folderGroupObj.hash] ?? '')}
          <div class="row wrap" style="padding: 10px 0;border-bottom: 1px dashed var(--border);align-items:center">
            <div class="cleanup-folder-thumb"><CardThumb backend={backend} volumeId={volumeId ?? ''} relPath={c.rel_path} alt="" /></div>
            <div class="grow"><strong>{c.filename}</strong><div class="small muted">{Math.round(c.size_bytes / 1024 / 10) / 100} MB · {c.taken_local?.slice(0, 10) ?? t('common.unknownDate')}</div></div>
            <span class="badge {kept ? 'success' : 'warn'}">{kept ? t('cleanup.dupStays') : t('cleanup.dupWillRemove')}</span>
          </div>
        {/each}
        <p class="small muted" style="margin: 12px 0 0">{t('cleanup.folderOtherFiles')}</p>
      </div>
    {/if}
  </main>
  {#if previewPhoto}
    <div class="cleanup-preview-overlay" use:previewDialog tabindex="-1" role="dialog" aria-modal="true" aria-label="{t('cleanup.previewAria')} {previewPhoto.filename}" onclick={(e) => { if (e.target === e.currentTarget) closePreview(); }}>
      <div class="cleanup-preview-box">
        <div class="row between wrap" style="margin-bottom: 10px">
          <strong style="font-size: 18px">{previewPhoto.filename}</strong>
          <button type="button" class="btn btn-secondary btn-sm" onclick={closePreview} aria-label={t('common.close')}>× {t('common.close')}</button>
        </div>
        {#if previewLoading}<div class="center" style="padding: 60px"><span class="spinner"></span></div>
        {:else if previewError}<div class="callout err">{previewError}</div>
        {:else if previewSrc}<img src={previewSrc} alt={previewPhoto.filename} style="max-width: 100%; max-height: 68vh; border-radius: 12px; display: block; margin: 0 auto" />
        {/if}
        <div class="row wrap" style="margin-top: 12px; align-items: center">
          <span class="small muted">{previewPhoto.taken_local?.slice(0, 10) ?? t('common.unknownDate')} · {Math.round(previewPhoto.size_bytes / 1024 / 10) / 100} MB</span>
          <span class="grow"></span>
          <button type="button" class="btn {selected.has(previewPhoto.rel_path) ? 'btn-danger' : 'btn-primary'}" onclick={() => toggle(previewPhoto!.rel_path)}>
            {selected.has(previewPhoto.rel_path) ? t('cleanup.previewUnselect') : t('cleanup.previewSelect')}
          </button>
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .cleanup-screen .topbar { position: static; }
  .cleanup-grid2 { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 16px; }
  .cleanup-card { position: relative; display: flex; gap: 14px; align-items: flex-start; text-align: left; background: var(--surface); border: 1.5px solid var(--border); border-radius: 18px; padding: 16px; min-height: 112px; cursor: pointer; box-shadow: var(--shadow-soft); }
  .cleanup-card:hover { border-color: var(--primary); }
  .cleanup-card .grow { display: flex; flex-direction: column; gap: 2px; }
  .cleanup-card .grow strong, .cleanup-card .grow > span { display: block; }
  .cleanup-card.selected { border: 2.5px solid var(--primary); }
  .cleanup-card:disabled { opacity: .55; cursor: default; }
  .cleanup-icon { width: 58px; height: 58px; border-radius: 15px; background: var(--surface-2); display: grid; place-items: center; font-size: 26px; flex: 0 0 auto; }
  .cleanup-card.selected .cleanup-icon { background: var(--primary-soft); }
  .cleanup-check { position: absolute; top: 14px; right: 14px; width: 26px; height: 26px; border-radius: 50%; background: var(--primary); color: #fff; display: grid; place-items: center; font-weight: 800; }
  .cleanup-filters { display: flex; flex-wrap: wrap; gap: 12px; align-items: flex-end; padding: 14px 16px; margin: 14px 0; }
  .cleanup-photo-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); gap: 12px; }
  .cleanup-tile { position: relative; border: 2px solid var(--border); border-radius: 14px; overflow: hidden; background: var(--surface); text-align: left; display: flex; flex-direction: column; }
  .cleanup-tile:hover { border-color: var(--primary); }
  .cleanup-tile.selected { border: 3px solid var(--danger); }
  .cleanup-tile-select { background: none; border: 0; padding: 0; text-align: left; cursor: pointer; display: flex; flex-direction: column; width: 100%; }
  .cleanup-tile-zoom { position: absolute; right: 8px; bottom: 34px; width: 34px; height: 34px; border-radius: 50%; border: 1px solid var(--border); background: rgba(255,255,255,.94); cursor: pointer; display: grid; place-items: center; font-size: 16px; }
  .cleanup-tile-zoom:hover { border-color: var(--primary); background: var(--primary-soft); }
  .cleanup-tile-img { display: block; aspect-ratio: 1; overflow: hidden; background: #e9e5db; }
  .cleanup-tile-img :global(.thumb) { width: 100%; height: 100%; }
  .cleanup-tile-check { position: absolute; top: 8px; left: 8px; width: 26px; height: 26px; border-radius: 8px; border: 2px solid #fff; background: rgba(255,255,255,.9); color: transparent; display: grid; place-items: center; font-weight: 800; }
  .cleanup-tile.selected .cleanup-tile-check { background: var(--danger); border-color: var(--danger); color: #fff; }
  .cleanup-tile-tag { position: absolute; top: 8px; right: 8px; border-radius: 999px; background: var(--danger); color: #fff; font-size: 12px; font-weight: 700; padding: 2px 8px; }
  .cleanup-tile-name { padding: 6px 8px; font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .cleanup-footer { position: sticky; bottom: 14px; margin-top: 22px; display: flex; gap: 12px; align-items: center; flex-wrap: wrap; background: var(--surface); border: 1px solid var(--border); border-radius: 18px; padding: 12px 16px; box-shadow: var(--shadow); z-index: 5; }
  .cleanup-verify { display: flex; gap: 10px; align-items: center; padding: 16px; }
  .cleanup-checks { padding: 16px; margin-top: 14px; }
  .cleanup-checks > .row + .row { margin-top: 8px; }
  .cleanup-done-mark { width: 64px; height: 64px; border-radius: 50%; background: var(--success-soft); border: 2px solid var(--success); color: var(--success); display: grid; place-items: center; font-size: 34px; font-weight: 800; margin-bottom: 18px; }
  .dup-card { flex-direction: column; align-items: stretch; gap: 10px; }
  .cleanup-dup-thumb { width: 64px; height: 64px; border-radius: 12px; overflow: hidden; border: 2px solid var(--primary); flex: 0 0 auto; display: inline-block; }
  .cleanup-folder-thumb { width: 64px; height: 64px; border-radius: 12px; overflow: hidden; border: 2px solid var(--border); flex: 0 0 auto; }
  .cleanup-dup-thumb :global(.thumb), .cleanup-folder-thumb :global(.thumb) { width: 100%; height: 100%; }
  .cleanup-preview-overlay { position: fixed; inset: 0; z-index: 120; background: rgba(19,23,26,.82); display: grid; place-items: center; padding: 24px; }
  .cleanup-preview-box { width: min(980px, 94vw); max-height: 92vh; overflow: auto; background: var(--surface); color: var(--ink); border-radius: 20px; padding: 20px 22px; box-shadow: 0 20px 60px rgba(0,0,0,.45); }
  @media (max-width: 800px) { .cleanup-grid2 { grid-template-columns: 1fr; } }
</style>
