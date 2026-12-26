<script lang="ts">
  import { onDestroy } from 'svelte';
  import Unwanted from './Unwanted.svelte';
  import PhotoPreview from './PhotoPreview.svelte';
  import type { Backend, CleanupCheck, CleanupPhoto, ConnectedVolume, DeleteRequest, DuplicateGroup } from '../types';
  import CardThumb from './CardThumb.svelte';
  import CheckProgress from './CheckProgress.svelte';
  import Icon, { type IconName } from './Icon.svelte';
  import { formatDate, photoCount } from '../format';
  import { t, localizeError } from '../i18n.svelte';
  import { errorMessage } from '../state/toasts.svelte';

  let {
    backend,
    volumes = [],
    initialVolumeId = null,
    initialAction = 'remove',
    onBack,
    onHome,
    onDelete,
  }: {
    backend: Backend;
    volumes?: ConnectedVolume[];
    initialVolumeId?: string | null;
    /** `unwanted` with a drive goes straight to choosing photos. */
    initialAction?: 'remove' | 'unwanted';
    onBack: () => void;
    onHome: () => void;
    onDelete: (request: DeleteRequest) => void;
  } = $props();

  type Step = 'hub' | 'select' | 'review' | 'working' | 'done' | 'duplicates' | 'folder' | 'unwanted';
  let step = $state<Step>(initialAction === 'unwanted' && initialVolumeId ? 'unwanted' : 'hub');
  let volumeId = $state<string | null>(initialVolumeId);
  let driveAction = $state<'remove' | 'unwanted' | 'duplicates'>(initialAction);
  // Came straight from "choose photos to delete": the first screen was never seen.
  const openedOnPhotos = initialAction === 'unwanted' && initialVolumeId != null;
  let unwantedVolume = $state<string | null>(initialAction === 'unwanted' ? initialVolumeId : null);
  let photos = $state<CleanupPhoto[]>([]);
  let total = $state(0);
  /** Rises when files changed, so the picker reads the drive again. */
  let revision = $state(0);
  let removeVolume = $state<string | null>(null);
  let hasBin = $state(false);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let selected = $state<Set<string>>(new Set());
  let checks = $state<CleanupCheck[]>([]);
  let verifyBusy = $state(false);
  let verifyDone = $state(false);
  let report = $state<{ removed: string[]; kept: CleanupCheck[] } | null>(null);
  let dupGroups = $state<DuplicateGroup[]>([]);
  let dupKeep = $state<Record<string, string>>({});
  let dupIncluded = $state<Set<string>>(new Set());
  let folderGroup = $state<string | null>(null);
  let folderCopy = $state<string | null>(null);
  let dupInfo = $state<string | null>(null);
  let previewPhoto = $state<CleanupPhoto | null>(null);
  let workLabel = $state('');
  let loadedDupVolumeId = $state<string | null>(null);

  const online = $derived(volumes.filter((v) => v.online));
  const volume = $derived(volumes.find((v) => v.volume.id === volumeId) ?? null);
  const volumeName = $derived(volume ? (volume.volume.worker_name ?? volume.volume.label ?? volume.volume.id) : '');
  const isCard = $derived(!!volume && volume.looks_like_card);
  const isDrive = $derived(!!volume && !isCard);

  const selectedCount = $derived(selected.size);
  const stayCount = $derived(total - selected.size);
  const eligibleCount = $derived(checks.filter((c) => c.ok).length);
  const dayOf = (taken: string | null | undefined) => (taken ? formatDate(taken.slice(0, 10)) : t('common.unknownDate'));

  // Which check is the current one; an older answer is ignored.
  let dupRun = 0;
  let verifyRun = 0;
  let stopping = $state(false);
  /** Leaving a screen ends its check, so it does not keep the drive busy. */
  function stopChecks() {
    if (!loading && !verifyBusy) return;
    void backend.task_stop();
    dupRun++;
    verifyRun++;
    loading = false;
    verifyBusy = false;
  }
  onDestroy(stopChecks);
  async function startDuplicates(id: string) {
    const same = loadedDupVolumeId === id && dupGroups.length > 0;
    step = 'duplicates';
    if (!same) {
      dupInfo = null;
      loadedDupVolumeId = null;
      await loadDuplicates();
    }
  }
  async function loadDuplicates() {
    if (!volumeId) return;
    loading = true;
    error = null;
    const id = volumeId;
    const run = ++dupRun;
    dupGroups = [];
    try {
      hasBin = await backend.has_bin(id);
      if (run !== dupRun) return;
      const found = await backend.duplicates_scan(id);
      if (run !== dupRun || id !== volumeId) return;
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
      if (run === dupRun) error = errorMessage(e);
    } finally {
      if (run === dupRun) loading = false;
    }
  }
  async function onHubContinue() {
    if (!volumeId) return;
    if (driveAction === 'unwanted') {
      unwantedVolume = volumeId;
      step = 'unwanted';
    } else if (driveAction === 'remove') {
      removeVolume = volumeId;
      step = 'select';
    } else await startDuplicates(volumeId);
  }
  /** Files changed: the other lists must look again. */
  function forgetLists() {
    revision++;
    loadedDupVolumeId = null;
  }
  function toggle(rel: string) {
    const next = new Set(selected);
    if (next.has(rel)) next.delete(rel); else next.add(rel);
    selected = next;
  }
  async function openReview(chosen: CleanupPhoto[], count: number) {
    if (!volumeId || chosen.length === 0) return;
    photos = chosen;
    total = count;
    selected = new Set(chosen.map((p) => p.rel_path));
    step = 'review';
    verifyBusy = true;
    verifyDone = false;
    checks = [];
    error = null;
    const run = ++verifyRun;
    try {
      const found = await backend.cleanup_verify(volumeId, [...selected]);
      if (run === verifyRun) checks = found;
    } catch (e) {
      if (run === verifyRun) error = errorMessage(e);
    } finally {
      if (run === verifyRun) {
        verifyBusy = false;
        verifyDone = true;
      }
    }
  }
  async function confirmRemove() {
    if (!volumeId) return;
    step = 'working';
    workLabel = t('cleanup.workingRemove');
    stopping = false;
    error = null;
    try {
      report = await backend.cleanup_remove(volumeId, [...selected]);
    } catch (e) {
      error = errorMessage(e);
      step = 'review';
      return;
    } finally {
      forgetLists();
      removeVolume = null;
      unwantedVolume = null;
    }
    step = 'done';
  }

  /** Extra copies: the same question, progress and Undo as deleting photos. */
  function askRemoveCopies() {
    const id = volumeId;
    if (!id) return;
    const keepOf = new Map<string, string>();
    const items: CleanupPhoto[] = [];
    for (const g of dupGroups) {
      const keepRel = dupKeep[g.hash];
      if (!dupIncluded.has(g.hash) || !keepRel) continue;
      for (const c of g.copies) {
        if (c.rel_path === keepRel) continue;
        keepOf.set(c.rel_path, keepRel);
        const ext = c.filename.split('.').pop() ?? '';
        items.push({ photo_id: null, rel_path: c.rel_path, filename: c.filename, taken_local: c.taken_local, size_bytes: c.size_bytes, ext });
      }
    }
    if (items.length === 0) return;
    const permanent = !hasBin;
    onDelete({
      volumeId: id,
      items,
      hasBin,
      saved: new Set(keepOf.keys()),
      keptNote: t('cleanup.doneDupLead'),
      async remove(batch) {
        const byKeep = new Map<string, string[]>();
        for (const rel of batch) {
          const keep = keepOf.get(rel)!;
          byKeep.set(keep, [...(byKeep.get(keep) ?? []), rel]);
        }
        const out = { removed: [] as string[], kept: [] as CleanupCheck[] };
        for (const [keep, rels] of byKeep) {
          const r = await backend.duplicates_remove(id, keep, rels, permanent);
          out.removed.push(...r.removed);
          out.kept.push(...r.kept);
        }
        return out;
      },
      onRemoved(rels) {
        const gone = new Set(rels);
        dupGroups = dupGroups
          .map((g) => ({ ...g, copies: g.copies.filter((c) => !gone.has(c.rel_path)) }))
          .filter((g) => g.copies.length > 1);
        revision++;
      },
      onRestored(rels) {
        revision++;
        if (rels.length > 0 && volumeId === id) void loadDuplicates();
      },
    });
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
      revision++;
    } catch (e) {
      error = errorMessage(e);
    }
  }
  function openPreview(p: CleanupPhoto) {
    previewPhoto = p;
  }
  function openFolder(groupHash: string, rel: string) {
    folderGroup = groupHash;
    folderCopy = rel;
    step = 'folder';
  }
  const extraCount = $derived(
    dupGroups.reduce((sum, g) => sum + (dupIncluded.has(g.hash) ? g.copies.length - 1 : 0), 0),
  );
  const folderGroupObj = $derived(dupGroups.find((g) => g.hash === folderGroup) ?? null);
  const folderDir = $derived(folderGroupObj && folderCopy ? folderCopy.split('/').slice(0, -1).join('/') : '');
</script>

<div class="screen cleanup-screen">
  <div class="main" style="max-width: 1140px">
    {#if error}<div class="callout err" role="alert" style="margin-bottom: 16px">{error}</div>{/if}

    {#if step === 'hub'}
      <div class="start-kicker">{t('cleanup.kicker')}</div>
      <h1 style="font-size: 38px">{t('cleanup.hubTitle')}</h1>
      <p class="muted">{t('cleanup.hubSub')}</p>
      <h2 style="margin-top: 26px; font-size: 20px">{t('cleanup.chooseDevice')}</h2>
      <div class="cleanup-grid2">
        {#each online as v (v.volume.id)}
          {@const name = v.volume.worker_name ?? v.volume.label ?? v.volume.id}
          <button type="button" class="cleanup-card" class:selected={volumeId === v.volume.id} onclick={() => { volumeId = v.volume.id; }}>
            {#if volumeId === v.volume.id}<span class="cleanup-check" aria-hidden="true"><Icon name="check" /></span>{/if}
            <span class="cleanup-icon" aria-hidden="true"><Icon name={v.looks_like_card ? 'card' : 'drive'} size={28} /></span>
            <span class="grow">
              <strong>{name}</strong>
              <span class="small muted">{v.volume.label}{#if v.volume.last_letter} · {v.volume.last_letter}:{/if}</span>
              <span class="small strong" style="display:block">{v.looks_like_card ? t('cleanup.kindCard') : t('cleanup.kindDrive')}</span>
            </span>
          </button>
        {/each}
      </div>
      {#if online.length === 0}<div class="callout warn">{t('cleanup.noDrives')}</div>{/if}
      {#if volume}
        <h2 style="margin-top: 26px; font-size: 20px">{t('cleanup.chooseAction')}</h2>
        <div class="stack">
          {#each [['remove', 'select', t('cleanup.actionRemove'), t('cleanup.actionRemoveSub')], ['unwanted', 'trash', t('cleanup.actionUnwanted'), t('cleanup.actionUnwantedSub')], ['duplicates', 'copy', t('cleanup.actionDup'), t('cleanup.actionDupSub')]] as [key, icon, name, sub] (key)}
            <button type="button" class="cleanup-card" class:selected={driveAction === key} aria-pressed={driveAction === key} onclick={() => (driveAction = key as typeof driveAction)}>
              {#if driveAction === key}<span class="cleanup-check" aria-hidden="true"><Icon name="check" /></span>{/if}
              <span class="cleanup-icon" aria-hidden="true"><Icon name={icon as IconName} size={28} /></span>
              <span class="grow"><strong>{name}</strong><span class="small muted">{sub}</span></span>
            </button>
          {/each}
        </div>
        {#if driveAction === 'remove' && !isCard}<div class="callout warn" style="margin-top: 14px">{t('cleanup.libraryDriveWarn')}</div>{/if}
      {/if}
      <div class="callout info" style="margin-top: 18px">{t('cleanup.hubSafety')}</div>
      <div class="row wrap" style="margin-top: 20px">
        <button type="button" class="btn btn-secondary" onclick={onBack}>{t('common.cancel')}</button>
        <span class="push grow"></span>
        <button type="button" class="btn btn-primary btn-lg" disabled={!volumeId} onclick={onHubContinue}>{t('common.next')}</button>
      </div>

    {:else if step === 'review'}
      <button type="button" class="back-link" onclick={() => { stopChecks(); step = 'select'; }}><Icon name="back" /> {t('cleanup.back')}</button>
      <h1>{t('cleanup.reviewTitle')}</h1>
      <p class="muted"><strong>{isDrive ? t('cleanup.reviewLineDrive', { count: photoCount(selectedCount) }) : t('cleanup.reviewLine', { count: photoCount(selectedCount) })}</strong> {isDrive ? t('cleanup.reviewStayDrive', { n: stayCount }) : t('cleanup.reviewStay', { n: stayCount })}</p>
      {#if verifyBusy}
        <CheckProgress {backend} label={t('cleanup.checking')} />
      {:else if verifyDone}
        <div class="summary-box" style="display:flex;gap:0;background:var(--surface-2);border:1px solid var(--border);border-radius:16px;padding:16px 0;margin:18px 0">
          <div style="flex:1;padding:4px 20px;border-right:1px solid var(--border)"><div style="font-size:30px;font-weight:800;color:var(--danger)">{eligibleCount}</div><div class="small muted">{isDrive ? t('cleanup.removeTheseDrive') : t('cleanup.removeThese')}</div></div>
          <div style="flex:1;padding:4px 20px;border-right:1px solid var(--border)"><div style="font-size:30px;font-weight:800;color:var(--primary)">{stayCount}</div><div class="small muted">{isDrive ? t('cleanup.stayTheseDrive') : t('cleanup.stayThese')}</div></div>
          <div style="flex:1;padding:4px 20px"><div style="font-size:30px;font-weight:800;color:var(--success)">{eligibleCount}</div><div class="small muted">{t('cleanup.savedCopies')}</div></div>
        </div>
        <div class="callout warn"><strong>{t('cleanup.forGood')}</strong> {t('cleanup.forGoodNote')}</div>
        <div class="row wrap" style="margin-top: 20px">
          <button type="button" class="btn btn-primary btn-lg" onclick={() => { selected = new Set(); step = 'hub'; }}>{isDrive ? t('cleanup.keepSafeDrive') : t('cleanup.keepSafe')}</button>
          <span class="grow"></span>
          <button type="button" class="btn btn-danger" disabled={eligibleCount === 0} onclick={confirmRemove}>{isDrive ? t('cleanup.removeBtnDrive', { count: photoCount(eligibleCount) }) : t('cleanup.removeBtn', { count: photoCount(eligibleCount) })}</button>
        </div>
        <div class="cleanup-checks card card-flat">
          {#each checks as c (c.rel_path)}
            {@const photo = photos.find((p) => p.rel_path === c.rel_path)}
            <div class="row" style="gap: 8px;padding: 6px 0;align-items:center">
              <span class={c.ok ? 'strong' : 'muted'} style={c.ok ? 'color: var(--success)' : ''}><Icon name={c.ok ? 'check' : 'close'} /></span>
              <span class="grow">{c.filename}</span>
              <span class="small muted">{c.ok ? t('cleanup.checkOk') : t('cleanup.checkKept')}</span>
              {#if photo}<button type="button" class="btn btn-ghost btn-sm" onclick={() => openPreview(photo)}>{t('cleanup.previewAria')}</button>{/if}
            </div>
          {/each}
          <p class="small muted" style="margin: 10px 0 0">{t('cleanup.verifyNote')}</p>
        </div>
      {/if}

    {:else if step === 'working'}
      <div class="center" style="padding: 50px 0">
        <CheckProgress {backend} label={stopping ? t('cleanup.stopping') : workLabel} />
        <p class="muted">{t('cleanup.keepConnected')}</p>
        <button type="button" class="btn btn-secondary btn-lg" disabled={stopping} onclick={() => { stopping = true; void backend.task_stop(); }}>{t('cleanup.stop')}</button>
      </div>

    {:else if step === 'done'}
      {@const removed = report?.removed.length ?? 0}
      {@const kept = report?.kept.length ?? 0}
      <div class="cleanup-done-mark" aria-hidden="true"><Icon name="check" size={40} /></div>
      <h1>{isDrive ? t('cleanup.doneTitleDrive', { count: photoCount(removed) }) : t('cleanup.doneTitle', { count: photoCount(removed) })}</h1>
      <p class="lead" style="font-size: 20px;font-weight: 700">{isDrive ? t('cleanup.doneLeadDrive', { count: photoCount(total - removed) }) : t('cleanup.doneLead', { count: photoCount(total - removed) })}</p>
      <div class="callout ok" style="margin: 18px 0">{t('cleanup.doneCheck', { removed, kept })}</div>
      {#if isCard}<div class="callout info"><strong>{t('cleanup.cameraSafeTitle')}</strong><br><span class="small">{t('cleanup.cameraSafeBody')}</span></div>{/if}
      <div class="row wrap" style="margin-top: 20px">
        <button type="button" class="btn btn-secondary" onclick={onHome}>{t('cleanup.backHome')}</button>
      </div>

    {:else if step === 'duplicates'}
      <button type="button" class="back-link" onclick={() => { stopChecks(); step = 'hub'; }}><Icon name="back" /> {t('cleanup.back')}</button>
      <div class="start-kicker">{t('cleanup.dupKicker')}</div>
      <h1>{loading ? t('cleanup.scanningDup') : error && dupGroups.length === 0 ? t('cleanup.dupFailed') : dupGroups.length === 0 ? t('cleanup.noDup') : t('cleanup.dupFound', { n: dupGroups.reduce((s, g) => s + g.copies.length - 1, 0) })}</h1>
      {#if dupInfo}<div class="callout info" style="margin-bottom: 12px">{dupInfo}</div>{/if}
      {#if loading}<CheckProgress {backend} label={t('cleanup.scanningDup')} titled />
      {:else if error && dupGroups.length === 0}
        <div class="empty"><button type="button" class="btn btn-primary" onclick={loadDuplicates}>{t('common.retry')}</button></div>
      {:else if dupGroups.length > 0}
        <p class="muted">{t('cleanup.dupIntro')}</p>
        <div class="callout {hasBin ? 'info' : 'warn'}">{#if hasBin}{t('unwanted.binNote')}{:else}<strong>{t('delete.noBin')}</strong> {t('unwanted.noBinNote')}{/if}</div>
        <div class="stack" style="margin-top: 18px">
          {#each dupGroups as g (g.hash)}
            {@const keepRel = dupKeep[g.hash] ?? ''}
            {@const inc = dupIncluded.has(g.hash)}
            <div class="card" style="padding: 18px">
              <div class="row between wrap">
                <strong>{t('cleanup.dupSamePhoto')} · {dayOf(g.copies[0]?.taken_local)}</strong>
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
                      <div class="small muted">{Math.round(c.size_bytes / 1024 / 10) / 100} MB · {dayOf(c.taken_local)}</div>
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
          <button type="button" class="btn btn-danger" disabled={extraCount === 0} onclick={askRemoveCopies}>{hasBin ? t('cleanup.dupRemoveBtn', { n: extraCount }) : t('cleanup.dupDeleteBtn', { n: extraCount })}</button>
        </div>
      {/if}

    {:else if step === 'folder' && folderGroupObj}
      <button type="button" class="back-link" onclick={() => (step = 'duplicates')}><Icon name="back" /> {t('cleanup.backDup')}</button>
      <div class="start-kicker">{t('cleanup.folderOn', { drive: volumeName })}</div>
      <h1 style="word-break: break-word">{folderDir}</h1>
      <p class="muted">{t('cleanup.folderIntro')}</p>
      <div class="card card-flat" style="padding: 18px">
        <div class="small muted" style="margin-bottom: 12px">{volumeName} › {folderDir.split('/').join(' › ')}</div>
        {#each folderGroupObj.copies as c (c.rel_path)}
          {@const kept = c.rel_path === (dupKeep[folderGroupObj.hash] ?? '')}
          <div class="row wrap" style="padding: 10px 0;border-bottom: 1px dashed var(--border);align-items:center">
            <div class="cleanup-folder-thumb"><CardThumb backend={backend} volumeId={volumeId ?? ''} relPath={c.rel_path} alt="" /></div>
            <div class="grow"><strong>{c.filename}</strong><div class="small muted">{Math.round(c.size_bytes / 1024 / 10) / 100} MB · {dayOf(c.taken_local)}</div></div>
            <span class="badge {kept ? 'success' : 'warn'}">{kept ? t('cleanup.dupStays') : t('cleanup.dupWillRemove')}</span>
          </div>
        {/each}
        <p class="small muted" style="margin: 12px 0 0">{t('cleanup.folderOtherFiles')}</p>
      </div>
    {/if}
    {#if removeVolume}
      {#key `${removeVolume}:${revision}`}
        <div hidden={step !== 'select'}>
          <Unwanted {backend} volumeId={removeVolume} mode="saved" onReview={openReview} {onDelete} onChanged={forgetLists} onBack={() => (step = 'hub')} />
        </div>
      {/key}
    {/if}
    {#if unwantedVolume}
      {#key unwantedVolume}
        <div hidden={step !== 'unwanted'}>
          <Unwanted {backend} volumeId={unwantedVolume} {onDelete} onChanged={forgetLists} onBack={openedOnPhotos ? onBack : () => (step = 'hub')} />
        </div>
      {/key}
    {/if}
  </div>
  {#if previewPhoto}
    {@const p = previewPhoto}
    <PhotoPreview {backend} volumeId={volumeId ?? ''} photo={p} chosen={selected.has(p.rel_path)} chooseLabel={t('cleanup.previewSelect')} unchooseLabel={t('cleanup.previewUnselect')} onToggle={() => toggle(p.rel_path)} onClose={() => (previewPhoto = null)} />
  {/if}
</div>

<style>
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
  .cleanup-verify { display: flex; gap: 10px; align-items: center; padding: 16px; }
  .cleanup-checks { padding: 16px; margin-top: 14px; }
  .cleanup-checks > .row + .row { margin-top: 8px; }
  .cleanup-done-mark { width: 64px; height: 64px; border-radius: 50%; background: var(--success-soft); border: 2px solid var(--success); color: var(--success); display: grid; place-items: center; font-size: 34px; font-weight: 800; margin-bottom: 18px; }
  .dup-card { flex-direction: column; align-items: stretch; gap: 10px; }
  .cleanup-dup-thumb { width: 64px; height: 64px; border-radius: 12px; overflow: hidden; border: 2px solid var(--primary); flex: 0 0 auto; display: inline-block; }
  .cleanup-folder-thumb { width: 64px; height: 64px; border-radius: 12px; overflow: hidden; border: 2px solid var(--border); flex: 0 0 auto; }
  .cleanup-dup-thumb :global(.thumb), .cleanup-folder-thumb :global(.thumb) { width: 100%; height: 100%; }
  @media (max-width: 800px) { .cleanup-grid2 { grid-template-columns: 1fr; } }
</style>
