<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import type { Album, Backend, CardScan, ConflictItem, ConnectedVolume, IngestPlan, PlanIssue, RunOutcome, Settings, UndoReport } from '../types';
  import CardThumb from './CardThumb.svelte';
  import PhotoThumb from './PhotoThumb.svelte';
  import { photoCount, formatBytes, formatDate, formatMonth, formatGB } from '../format';
  import { toast, errorMessage } from '../state/toasts.svelte';
  import { t, localizeError } from '../i18n.svelte';
  import { enterDialog, trapTabKey } from '../a11y';

  let {
    backend,
    volumeId: initialVolumeId,
    volumes = [],
    settings = null,
    albums,
    onDone,
  }: {
    backend: Backend;
    /** The card/drive to scan, or `null` to let the user pick the source first. */
    volumeId: string | null;
    volumes?: ConnectedVolume[];
    settings?: Settings | null;
    albums: Album[];
    onDone: () => Promise<void> | void;
  } = $props();

  type Step = 'source' | 'scanning' | 'card' | 'choose' | 'album' | 'confirm' | 'conflict' | 'copying' | 'paused' | 'done' | 'ejected' | 'eject_failed';

  let step = $state<Step>('scanning');
  let activeId = $state<string | null>(initialVolumeId);
  let dialogEl = $state<HTMLElement | null>(null);
  let restoreFocus: (() => void) | null = null;

  onMount(() => {
    restoreFocus = enterDialog(dialogEl);
  });

  onDestroy(() => {
    restoreFocus?.();
  });

  function onDialogKey(e: KeyboardEvent) {
    if (e.key === 'Escape' && canLeave) {
      e.preventDefault();
      void finish();
      return;
    }
    if (e.key === 'Tab') trapTabKey(e, dialogEl);
  }

  // Reads the source drive from state (non-null once a source was chosen).
  function sourceId(): string {
    return activeId ?? '';
  }

  // Candidate source drives, in the order the picker shows them: the assigned
  // ingest drive first, then cards, then removable drives, then other drives.
  // The destination drive is skipped unless it is the only connected volume.
  // The picker looks at what is connected right now, so a drive that got a new
  // letter (or a different card reader) needs no reconfiguration.
  let sourceCandidates = $derived.by<ConnectedVolume[]>(() => {
    const online = volumes.filter((v) => v.online);
    const withoutDest = online.filter((v) => v.volume.id !== settings?.destination_volume_id);
    const pool = withoutDest.length > 0 ? withoutDest : online;
    const ingestId = settings?.ingest_volume_id;
    const rank = (v: ConnectedVolume) =>
      v.volume.id === ingestId ? 0 : v.looks_like_card ? 1 : v.volume.is_removable ? 2 : 3;
    return [...pool].sort(
      (a, b) => rank(a) - rank(b) || (a.volume.last_letter ?? 'Z').localeCompare(b.volume.last_letter ?? 'Z')
    );
  });
  let destinationId = $state<string | null>(null);
  let destinationChoices = $derived.by<ConnectedVolume[]>(() => {
    const online = volumes.filter((v) => v.online && v.volume.id !== activeId);
    const pref = settings?.destination_volume_id;
    const rank = (v: ConnectedVolume) =>
      v.volume.id === pref ? 0 : v.looks_like_card ? 3 : v.volume.is_removable ? 2 : 1;
    return [...online].sort((a, b) => {
      const ra = rank(a);
      const rb = rank(b);
      if (ra !== rb) return ra - rb;
      return sourceLabel(a).localeCompare(sourceLabel(b));
    });
  });
  function defaultDestination(source: string): string | null {
    const choices = volumes.filter((v) => v.online && v.volume.id !== source);
    const pref = settings?.destination_volume_id;
    if (pref && choices.some((v) => v.volume.id === pref)) return pref;
    if (choices.length === 1) return choices[0].volume.id;
    return null;
  }
  function chooseSource(id: string) {
    activeId = id;
    void load(id);
  }
  function sourceLabel(cv: ConnectedVolume): string {
    const name = cv.volume.worker_name ?? cv.volume.label ?? t('common.driveFallback');
    return `${name}${cv.volume.last_letter ? ` (${cv.volume.last_letter}:)` : ''}`;
  }
  function sourceKind(cv: ConnectedVolume): string {
    return cv.looks_like_card
      ? t('wizard.sourceKindCard')
      : cv.volume.is_removable
        ? t('wizard.sourceKindRemovable')
        : t('wizard.sourceKindDrive');
  }
  /** Localized explanation of a plan issue (from `code` + `detail`). */
  function issueText(issue: PlanIssue): string {
    switch (issue.code) {
      case 'no_plan':
        return t('wizard.issueNoPlan');
      case 'year_not_in_plan':
        return t('wizard.issueYear', { year: issue.detail ?? '' });
      case 'drive_missing':
        return t('wizard.issueDrive', { name: issue.detail ?? '' });
      case 'drive_full':
        return t('wizard.issueFull', { name: issue.detail ?? '' });
      default:
        return localizeError(issue.code, issue.message);
    }
  }
  function backToSource() {
    step = 'source';
    scanError = null;
  }
  let scan = $state<CardScan | null>(null);
  let scanError = $state<string | null>(null);
  let selected = $state<Set<string>>(new Set());

  // ---- album ("map") step -----------------------------------------------------
  // One decision at a time: first choose "Nieuwe map" / "Bestaande map" / "Zonder map".
  // Only the chosen path shows its own screen (name input or existing tiles).
  let albumList = $state<Album[]>([...albums]);
  let albumMode = $state<'pick' | 'new' | 'existing'>('pick');
  let albumId = $state<number | null>(null);
  let newAlbumName = $state('');
  let similarAlbum = $state<Album | null>(null);
  let creatingAlbum = $state(false);
  let albumError = $state<string | null>(null);

  let plan = $state<IngestPlan | null>(null);
  let planLoading = $state(false);
  let planError = $state<string | null>(null);

  let conflictIdx = $state(0);
  let keepDups = $state<string[]>([]);

  let jobId = $state<string | null>(null);
  let jobBusy = $state(false);
  let copyDone = $state(0);
  let copyTotal = $state(0);
  let outcome = $state<RunOutcome | null>(null);
  let pauseInfo = $state<RunOutcome | null>(null);
  let failureMessage = $state<string | null>(null);

  let undoBusy = $state(false);
  let undoReport = $state<UndoReport | null>(null);

  let ejecting = $state(false);
  let ejectError = $state<string | null>(null);

  // ---- virtualised pick grid (a card usually holds hundreds of photos) --------
  const GAP = 10;
  const MIN_TILE = 132;
  const VIEW_H = 430;
  let pickWidth = $state(720);
  let pickScrollTop = $state(0);
  let pickScrollEl = $state<HTMLElement | null>(null);
  let cols = $derived(Math.max(1, Math.floor((Math.max(pickWidth, 200) + GAP) / (MIN_TILE + GAP))));
  let tileW = $derived((Math.max(pickWidth, 200) - GAP * (cols - 1)) / cols);
  let tileH = $derived(Math.round(tileW * 0.75));
  let rowH = $derived(tileH + GAP);
  let totalRows = $derived(Math.ceil((scan?.photos.length ?? 0) / cols));
  let startRow = $derived(Math.max(0, Math.floor(pickScrollTop / rowH) - 1));
  let endRow = $derived(Math.min(totalRows, Math.ceil((pickScrollTop + VIEW_H) / rowH) + 1));
  let visibleIdx = $derived.by(() => {
    const out: number[] = [];
    const total = scan?.photos.length ?? 0;
    for (let i = startRow * cols; i < Math.min(total, endRow * cols); i++) out.push(i);
    return out;
  });

  // progress dots: card → choose → album → confirm → copying → done
  let stepIndex = $derived.by(() => {
    switch (step) {
      case 'source':
      case 'scanning':
      case 'card':
        return 0;
      case 'choose':
        return 1;
      case 'album':
        return 2;
      case 'confirm':
      case 'conflict':
        return 3;
      case 'copying':
      case 'paused':
        return 4;
      default:
        return 5;
    }
  });
  const DOT_COUNT = 6;

  let chosenCount = $derived(selected.size);
  let currentConflict = $derived<ConflictItem | null>(plan && plan.conflicts.length ? plan.conflicts[conflictIdx] ?? null : null);
  let albumName = $derived(albumId != null ? albumList.find((a) => a.id === albumId)?.name ?? null : null);
  let canLeave = $derived(step !== 'copying' && step !== 'scanning');

  let cardTitle = $derived.by(() => {
    const n = scan?.photos.length ?? 0;
    return n === 1 ? t('wizard.cardTitleOne') : t('wizard.cardTitleMany', { n });
  });
  let cardMeta = $derived.by(() => {
    if (!scan) return '';
    const parts: string[] = [scan.volume_name, formatBytes(scan.total_bytes)];
    if (scan.first_year != null && scan.last_year != null) {
      parts.push(scan.first_year === scan.last_year ? String(scan.first_year) : `${scan.first_year}–${scan.last_year}`);
    }
    return parts.join(' · ');
  });
  let suggestedName = $derived(suggestAlbumName());
  let confirmSentence = $derived(
    plan
      ? plan.album
        ? t('wizard.putInMap', { count: photoCount(plan.selected_count), name: plan.album.name })
        : t('wizard.putNoMap', { count: photoCount(plan.selected_count) })
      : ''
  );
  let doneSentence = $derived.by(() => {
    if (!outcome) return '';
    const one = outcome.done === 1;
    const count = one ? 1 : outcome.done;
    if (albumName) {
      return one
        ? t('wizard.doneSavedInMapOne', { name: albumName })
        : t('wizard.doneSavedInMapMany', { n: count, name: albumName });
    }
    return one ? t('wizard.doneSavedNoMapOne') : t('wizard.doneSavedNoMapMany', { n: count });
  });

  onMount(() => {
    if (initialVolumeId) void load(initialVolumeId);
    else step = 'source';
  });

  async function load(id: string) {
    activeId = id;
    destinationId = defaultDestination(id);
    step = 'scanning';
    scanError = null;
    scan = null;
    selected = new Set();
    try {
      scan = await backend.card_scan(id);
      selected = new Set(scan.photos.map((p) => p.rel_path));
      backend.albums().then((a) => (albumList = a)).catch(() => {});
      step = 'card';
    } catch (e) {
      scanError = errorMessage(e);
      step = 'card';
    }
  }

  /** Friendly new-map name from the capture dates, e.g. "Juli 2026", "2026", "2025–2026". */
  function suggestAlbumName(): string {
    if (!scan) return t('wizard.defaultMapName');
    const dated = scan.photos.filter((p) => selected.has(p.rel_path) && p.taken_year != null && p.taken_month != null);
    let base = t('common.unknownDate');
    if (dated.length > 0) {
      const yms = new Set(dated.map((p) => `${p.taken_year}-${p.taken_month}`));
      const years = [...new Set(dated.map((p) => p.taken_year!))].sort((a, b) => a - b);
      if (yms.size === 1) {
        const [y, m] = [...yms][0].split('-').map(Number);
        const s = formatMonth(y, m);
        base = s.charAt(0).toUpperCase() + s.slice(1);
      } else if (years.length === 1) {
        base = String(years[0]);
      } else {
        base = `${years[0]}–${years[years.length - 1]}`;
      }
    }
    const taken = new Set(albumList.map((a) => a.name.toLowerCase()));
    let name = base;
    let n = 2;
    while (taken.has(name.toLowerCase())) {
      name = `${base} (${n})`;
      n++;
    }
    return name;
  }

  function toggle(rel: string) {
    const next = new Set(selected);
    if (next.has(rel)) next.delete(rel);
    else next.add(rel);
    selected = next;
  }
  function selectAll() {
    if (!scan) return;
    selected = new Set(scan.photos.map((p) => p.rel_path));
  }
  function selectNone() {
    selected = new Set();
  }
  function goChoose() {
    step = 'choose';
    pickScrollTop = 0;
    queueMicrotask(() => pickScrollEl?.scrollTo({ top: 0 }));
  }

  // ---- map ("album") step -------------------------------------------------------
  function startNewMap() {
    albumId = null;
    newAlbumName = suggestAlbumName();
    similarAlbum = null;
    albumError = null;
    albumMode = 'new';
  }
  function startExistingMap() {
    if (albumList.length === 0) return;
    similarAlbum = null;
    albumMode = 'existing';
  }
  function backToPick() {
    albumMode = 'pick';
    albumError = null;
    similarAlbum = null;
  }
  async function withoutMap() {
    albumId = null;
    await goConfirm();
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
  async function confirmNewAlbum(useSimilar: boolean) {
    albumError = null;
    const name = newAlbumName.trim();
    if (useSimilar && similarAlbum) {
      albumId = similarAlbum.id;
      await goConfirm();
      return;
    }
    if (!name) {
      albumError = t('library.typeNameFirst');
      return;
    }
    creatingAlbum = true;
    try {
      const a = await backend.create_album(name, 'client');
      albumList = await backend.albums();
      albumId = a.id;
      await goConfirm();
    } catch (e) {
      albumError = errorMessage(e);
    } finally {
      creatingAlbum = false;
    }
  }
  async function pickExisting(a: Album) {
    albumId = a.id;
    await goConfirm();
  }
  function backToAlbum() {
    step = 'album';
    albumMode = 'pick';
  }

  async function goConfirm() {
    if (chosenCount === 0) return;
    planLoading = true;
    planError = null;
    try {
      plan = await backend.plan_ingest(sourceId(), [...selected], albumId, destinationId);
      conflictIdx = 0;
      keepDups = [];
      step = 'confirm';
    } catch (e) {
      planError = errorMessage(e);
      step = 'confirm';
    } finally {
      planLoading = false;
    }
  }

  function onConfirmClick() {
    if (!plan || !plan.can_start) return;
    if (plan.conflicts.length > 0) {
      conflictIdx = 0;
      step = 'conflict';
    } else {
      void startCopy();
    }
  }

  function decideConflict(keep: boolean) {
    const c = currentConflict;
    if (!c || !plan) return;
    if (keep) keepDups = [...keepDups, c.rel_path];
    conflictIdx++;
    if (conflictIdx >= plan.conflicts.length) {
      void startCopy();
    }
  }

  async function startCopy() {
    if (!plan) return;
    undoReport = null;
    copyDone = 0;
    copyTotal = chosenCount;
    step = 'copying';
    jobBusy = true;
    try {
      const job = await backend.start_ingest(sourceId(), [...selected], albumId, keepDups, destinationId);
      jobId = job.id;
      await runJob(job.id);
    } catch (e) {
      failureMessage = errorMessage(e);
      pauseInfo = null;
      step = 'paused';
    } finally {
      jobBusy = false;
    }
  }

  async function runJob(id: string) {
    jobBusy = true;
    // While the copy runs, poll the journal so "Bezig met kopiëren" can show
    // real progress ("12 van 240") instead of an endless spinner.
    const refreshProgress = async () => {
      try {
        const view = await backend.job_view(id);
        copyTotal = view.items.length;
        copyDone = view.items.filter((i) => i.state === 'done' || i.state === 'skipped' || i.state === 'failed').length;
      } catch {
        /* progress is best-effort */
      }
    };
    await refreshProgress();
    const poll = setInterval(() => { void refreshProgress(); }, 600);
    try {
      const out = await backend.run_job(id);
      await refreshProgress();
      outcome = out;
      if (out.state === 'done') {
        pauseInfo = null;
        step = 'done';
      } else {
        pauseInfo = out;
        failureMessage = out.error ? localizeError('error', out.error) : null;
        step = 'paused';
      }
    } catch (e) {
      pauseInfo = null;
      failureMessage = errorMessage(e);
      step = 'paused';
    } finally {
      clearInterval(poll);
      jobBusy = false;
    }
  }

  function resume() {
    if (jobId && !jobBusy) void runJob(jobId);
  }

  async function undo() {
    if (!jobId || undoBusy) return;
    undoBusy = true;
    try {
      undoReport = await backend.undo_job(jobId);
      toast(t('wizard.undoToast'), 'success', 5000);
    } catch (e) {
      const code = e && typeof e === 'object' && 'code' in e ? (e as { code: string }).code : '';
      toast(code === 'drive_missing' ? t('wizard.undoConnectDrive') : errorMessage(e), code === 'drive_missing' ? 'warn' : 'err');
    } finally {
      undoBusy = false;
    }
  }

  async function eject() {
    if (ejecting) return;
    ejecting = true;
    ejectError = null;
    try {
      await backend.eject_volume(sourceId());
      step = 'ejected';
    } catch (e) {
      ejectError = errorMessage(e);
      step = 'eject_failed';
    } finally {
      ejecting = false;
    }
  }

  async function finish() {
    await onDone();
  }

  function pausedTitle(): string {
    if (pauseInfo?.state === 'paused_card') return t('wizard.pausedCardTitle');
    if (pauseInfo?.state === 'paused_drive') return t('wizard.pausedDriveTitle');
    if (pauseInfo?.state === 'paused_full') return t('wizard.pausedFullTitle');
    return t('wizard.pausedErrorTitle');
  }
  function pausedBody(): string {
    if (pauseInfo?.state === 'paused_card') return t('wizard.pausedCardBody');
    if (pauseInfo?.state === 'paused_drive') return t('wizard.pausedDriveBody');
    if (pauseInfo?.state === 'paused_full') return t('wizard.pausedFullBody');
    return failureMessage ?? t('wizard.tryAgain');
  }
</script>

<svelte:window onkeydown={onDialogKey} />

<div class="overlay">
  <div class="wizard" bind:this={dialogEl} tabindex="-1" role="dialog" aria-modal="true" aria-label={t('wizard.aria')}>
    <div class="wizard-head">
      <div class="wizard-steps" aria-hidden="true">
        {#each Array(DOT_COUNT) as _, i}
          <span class="wizard-dot" class:done={i <= stepIndex} class:now={i === stepIndex}></span>
        {/each}
      </div>
      {#if canLeave}
        <button class="btn btn-ghost btn-sm" onclick={finish}>{t('app.dontKnow')}</button>
      {/if}
    </div>

    <div class="wizard-body">
      {#if step === 'source'}
        <h1>{t('wizard.sourceTitle')}</h1>
        <p class="meta">{t('wizard.sourceSub')}</p>
        {#if sourceCandidates.length === 0}
          <div class="callout warn">{t('wizard.sourceNone')}</div>
        {:else}
          <div class="source-list">
            {#each sourceCandidates as cv (cv.volume.id)}
              {@const isIngest = settings?.ingest_volume_id === cv.volume.id}
              <button class="source-row" onclick={() => chooseSource(cv.volume.id)}>
                <span class="source-icon" aria-hidden="true">{cv.looks_like_card ? '💳' : cv.volume.is_removable ? '💾' : '🖴'}</span>
                <span class="source-main">
                  <strong>{sourceLabel(cv)}</strong>
                  <span class="small muted">
                    {sourceKind(cv)}
                    {#if cv.volume.capacity_bytes > 0}· {t('wizard.sourceFree', { size: formatGB(cv.volume.free_bytes) })}{/if}
                  </span>
                </span>
                {#if isIngest}<span class="badge neutral">{t('wizard.ingestBadge')}</span>{/if}
              </button>
            {/each}
          </div>
        {/if}
        <div class="wizard-foot" style="padding-left: 0; padding-right: 0">
          <button class="btn btn-ghost" onclick={finish}>{t('common.notNow')}</button>
          <span class="push"></span>
        </div>
      {:else if step === 'scanning'}
        <div class="center" style="padding: 36px 0">
          <span class="spinner" style="width: 30px; height: 30px"></span>
          <h1 style="margin-top: 14px">{t('common.loading')}</h1>
        </div>
      {:else if step === 'card'}
        {#if scanError}
          <h1>{t('wizard.cardReadErrorTitle')}</h1>
          <div class="callout warn">{t('wizard.cardReadErrorBody')}</div>
          <div class="wizard-foot" style="padding-left: 0; padding-right: 0">
            {#if sourceCandidates.length > 1}
              <button class="btn btn-secondary" onclick={backToSource}>{t('wizard.otherDrive')}</button>
            {/if}
            <span class="push"></span>
            <button class="btn btn-primary btn-lg" onclick={finish}>{t('common.close')}</button>
          </div>
        {:else if scan}
          <h1>{cardTitle}</h1>
          <p class="meta">{cardMeta}</p>
          <label class="field" style="margin-top: 14px">
            <span>{t('wizard.destinationChoiceLabel')}</span>
            <select class="select" bind:value={destinationId} aria-label={t('wizard.destinationChoiceLabel')}>
              <option value={null}>{t('wizard.destinationChoose')}</option>
              {#each destinationChoices as cv (cv.volume.id)}
                <option value={cv.volume.id}>{sourceLabel(cv)} · {t('wizard.sourceFree', { size: formatGB(cv.volume.free_bytes) })}</option>
              {/each}
            </select>
            {#if destinationChoices.length === 0}
              <span class="small" style="color: var(--danger)">{t('wizard.destinationNone')}</span>
            {:else}
              <span class="small muted">{t('wizard.destinationChoiceNote')}</span>
            {/if}
          </label>
          {#if scan.photos.length > 0}
            <div class="samples" aria-hidden="true">
              {#each scan.photos.slice(0, 6) as p (p.rel_path)}
                <div class="sample"><CardThumb backend={backend} volumeId={sourceId()} relPath={p.rel_path} alt={p.filename} /></div>
              {/each}
            </div>
          {/if}
          <div class="wizard-foot" style="padding-left: 0; padding-right: 0">
            <button class="btn btn-ghost" onclick={finish}>{t('common.notNow')}</button>
            {#if sourceCandidates.length > 1}
              <button class="btn btn-secondary btn-sm" onclick={backToSource}>{t('wizard.otherDrive')}</button>
            {/if}
            <span class="push"></span>
            <button class="btn btn-primary btn-lg" disabled={scan.photos.length === 0 || !destinationId} onclick={goChoose}>{t('common.next')}</button>
          </div>
        {/if}
      {:else if step === 'choose' && scan}
        <h1>{t('wizard.chooseTitle')}</h1>
        <div class="row wrap" style="margin-bottom: 10px">
          <strong aria-live="polite">{t('wizard.chooseCount', { n: chosenCount, total: scan.photos.length })}</strong>
          <span class="push"></span>
          <button class="btn btn-secondary btn-sm" onclick={selectAll} title={t('wizard.selectAllTitle')}>{t('wizard.selectAll')}</button>
          <button class="btn btn-secondary btn-sm" onclick={selectNone} title={t('wizard.selectAllTitle')}>{t('wizard.selectNone')}</button>
        </div>
        <div
          class="pick-scroll"
          bind:this={pickScrollEl}
          bind:clientWidth={pickWidth}
          onscroll={(e) => (pickScrollTop = (e.currentTarget as HTMLElement).scrollTop)}
        >
          <div class="pick-canvas" style={`height: ${Math.max(0, totalRows * rowH - GAP)}px`}>
            {#each visibleIdx as i (i)}
              {@const p = scan.photos[i]}
              {@const on = selected.has(p.rel_path)}
              <button
                class="pick"
                class:selected={on}
                class:unselected={!on}
                style={`left: ${(i % cols) * (tileW + GAP)}px; top: ${Math.floor(i / cols) * rowH}px; width: ${tileW}px; height: ${tileH}px;`}
                aria-pressed={on}
                aria-label={t('wizard.tileAria', { filename: p.filename, date: p.taken_local ? formatDate(p.taken_local) : t('common.noDate'), state: on ? t('wizard.tileChosen') : t('wizard.tileNotChosen') })}
                onclick={() => toggle(p.rel_path)}
              >
                <span class="pick-img" class:dim={!on}><CardThumb backend={backend} volumeId={sourceId()} relPath={p.rel_path} alt="" video={p.is_video} /></span>
                <span class="check" aria-hidden="true">✓</span>
                <span class="pick-label">{p.is_video ? '▶ ' : ''}{p.taken_local ? formatDate(p.taken_local) : t('common.noDate')}</span>
              </button>
            {/each}
          </div>
        </div>
        <div class="wizard-foot" style="padding-left: 0; padding-right: 0">
          <button class="btn btn-secondary" onclick={() => (step = 'card')}>{t('common.back')}</button>
          <span class="push"></span>
          <button class="btn btn-primary btn-lg" disabled={chosenCount === 0} onclick={() => { backToPick(); step = 'album'; }}>{t('common.next')}</button>
        </div>
      {:else if step === 'album'}
        {#if albumMode === 'pick'}
          <h1>{t('wizard.mapQuestion')}</h1>
          <div class="choice-list">
            <button class="tile choice" onclick={startNewMap}>
              <span class="tile-icon" aria-hidden="true">＋</span>
              <span class="choice-text">
                <span class="tile-title">{t('wizard.mapNew')}</span>
                <span class="tile-sub">{t('wizard.mapNewSub', { name: suggestedName })}</span>
              </span>
            </button>
            <button class="tile choice" disabled={albumList.length === 0} onclick={startExistingMap}>
              <span class="tile-icon" aria-hidden="true">📁</span>
              <span class="choice-text">
                <span class="tile-title">{t('wizard.mapExisting')}</span>
                <span class="tile-sub">{albumList.length === 0 ? t('wizard.mapExistingNone') : t('wizard.mapExistingPick')}</span>
              </span>
            </button>
            <button class="tile choice" onclick={withoutMap}>
              <span class="tile-icon" aria-hidden="true">📥</span>
              <span class="choice-text">
                <span class="tile-title">{t('wizard.mapNone')}</span>
                <span class="tile-sub">{t('wizard.mapNoneSub')}</span>
              </span>
            </button>
          </div>
          <div class="wizard-foot" style="padding-left: 0; padding-right: 0">
            <button class="btn btn-secondary" onclick={() => (step = 'choose')}>{t('common.back')}</button>
          </div>
        {:else if albumMode === 'new'}
          <h1>{t('wizard.newMapTitle')}</h1>
          <p class="meta">{t('wizard.newMapMeta')}</p>
          <div class="row wrap">
            <input
              class="input grow"
              style="min-width: 240px"
              placeholder={t('library.newMapPlaceholder')}
              aria-label={t('library.newMapAria')}
              bind:value={newAlbumName}
              oninput={checkSimilar}
              onkeydown={(e) => { if (e.key === 'Enter' && !similarAlbum) confirmNewAlbum(false); }}
            />
            {#if similarAlbum}
              <button class="btn btn-secondary" onclick={() => confirmNewAlbum(true)}>{t('library.yesSimilar', { name: similarAlbum.name })}</button>
              <button class="btn btn-primary" disabled={creatingAlbum} onclick={() => confirmNewAlbum(false)}>{t('library.noNew')}</button>
            {:else}
              <button class="btn btn-primary btn-lg" disabled={creatingAlbum || !newAlbumName.trim()} onclick={() => confirmNewAlbum(false)}>
                {#if creatingAlbum}<span class="spinner" style="border-color: rgba(255, 255, 255, 0.4); border-top-color: #fff"></span>{/if}
                {t('common.next')}
              </button>
            {/if}
          </div>
          {#if similarAlbum}
            <p class="small" style="margin: 10px 0 0">{t('library.didYouMeanPrefix')} <strong>{similarAlbum.name}</strong>{t('library.didYouMeanSuffix')}</p>
          {/if}
          {#if albumError}<p class="callout err" style="margin: 10px 0 0">{albumError}</p>{/if}
          <div class="wizard-foot" style="padding-left: 0; padding-right: 0">
            <button class="btn btn-secondary" onclick={backToPick}>{t('common.back')}</button>
          </div>
        {:else}
          <h1>{t('wizard.chooseMapTitle')}</h1>
          <div class="tile-grid scroll-tiles">
            {#each albumList as a (a.id)}
              <button class="tile" onclick={() => pickExisting(a)}>
                <span class="tile-icon" aria-hidden="true">📁</span>
                <span class="tile-title">{a.name}</span>
                <span class="tile-sub">{photoCount(a.photo_count)}</span>
              </button>
            {/each}
          </div>
          <div class="wizard-foot" style="padding-left: 0; padding-right: 0">
            <button class="btn btn-secondary" onclick={backToPick}>{t('common.back')}</button>
          </div>
        {/if}
      {:else if step === 'confirm'}
        <h1>{t('wizard.confirmTitle')}</h1>
        {#if planError}
          <div class="callout err">{planError}</div>
          <div class="wizard-foot" style="padding-left: 0; padding-right: 0">
            <button class="btn btn-secondary" onclick={backToAlbum}>{t('common.back')}</button>
          </div>
        {:else if plan}
          <div class="summary-box">
            <p class="big">{confirmSentence}</p>
            <div class="summary-line"><span class="k">{t('wizard.to')}</span><span class="strong">{plan.target_summary}</span></div>
            <div class="summary-line"><span class="k">{t('wizard.yourCard')}</span><span>{t('wizard.cardStays')}</span></div>
            {#if plan.conflicts.length > 0}
              <div class="summary-line"><span class="k">{t('wizard.note')}</span><span>{plan.conflicts.length === 1 ? t('wizard.conflictOne') : t('wizard.conflictMany', { n: plan.conflicts.length })}</span></div>
            {/if}
          </div>
          {#if plan.issues.length > 0}
            <div class="callout warn" style="margin-top: 14px">
              <strong>{t('wizard.cannotYet')}</strong>
              <ul style="margin: 6px 0 0; padding-left: 20px">
                {#each [...new Set(plan.issues.map(issueText))] as msg}
                  <li>{msg}</li>
                {/each}
              </ul>
            </div>
          {/if}
          <div class="wizard-foot" style="padding-left: 0; padding-right: 0">
            <button class="btn btn-secondary" onclick={backToAlbum}>{t('common.back')}</button>
            <span class="push"></span>
            {#if plan.can_start}
              <button class="btn btn-primary btn-lg" onclick={onConfirmClick}>{t('wizard.yesPut')}</button>
            {:else}
              <button class="btn btn-secondary btn-lg" onclick={finish}>{t('common.close')}</button>
            {/if}
          </div>
        {/if}
      {:else if step === 'conflict' && currentConflict}
        <h1>{t('wizard.conflictTitle')}</h1>
        {#if (plan?.conflicts.length ?? 0) > 1}
          <p class="meta">{t('wizard.conflictQuestion', { n: conflictIdx + 1, total: plan?.conflicts.length ?? 0 })}</p>
        {/if}
        <div class="conflict-grid">
          <div class="conflict-card">
            <div class="conflict-thumb"><CardThumb backend={backend} volumeId={sourceId()} relPath={currentConflict.rel_path} alt={currentConflict.filename} /></div>
            <div class="conflict-meta">
              <span class="badge neutral">{t('wizard.conflictOnCard')}</span>
              <strong>{currentConflict.filename}</strong>
            </div>
          </div>
          <div class="conflict-card">
            <div class="conflict-thumb"><PhotoThumb backend={backend} photoId={currentConflict.existing_photo_id} tier="thumb" alt={currentConflict.filename} /></div>
            <div class="conflict-meta">
              <span class="badge success">{t('wizard.conflictInLibrary')}</span>
              <strong>{currentConflict.existing_album ?? t('wizard.conflictNoMap')}</strong>
            </div>
          </div>
        </div>
        <div class="wizard-foot" style="padding-left: 0; padding-right: 0">
          <button class="btn btn-primary btn-lg" onclick={() => decideConflict(false)}>
            {t('wizard.skip')} <span class="sub">{t('wizard.skipSub')}</span>
          </button>
          <button class="btn btn-secondary btn-lg" onclick={() => decideConflict(true)}>
            {t('wizard.keep')} <span class="sub">{t('wizard.keepSub')}</span>
          </button>
        </div>
      {:else if step === 'copying'}
        <div class="center" style="padding: 22px 0 10px">
          <span class="spinner" style="width: 34px; height: 34px"></span>
          <h1 style="margin-top: 16px">{t('wizard.copyingTitle')}</h1>
          {#if copyTotal > 0}
            <p class="meta" aria-live="polite">{t('wizard.copyingProgress', { done: copyDone, total: copyTotal })}</p>
            <div class="progress" role="progressbar" aria-label={t('wizard.copyingAria')} aria-valuemin="0" aria-valuemax={copyTotal} aria-valuenow={copyDone}><span style={`width: ${Math.round((copyDone / copyTotal) * 100)}%`}></span></div>
          {:else}
            <p class="meta">{t('wizard.copyingWait')}</p>
            <div class="progress indeterminate" role="progressbar" aria-label={t('wizard.copyingAria')}><span></span></div>
          {/if}
        </div>
      {:else if step === 'paused'}
        <h1>{pausedTitle()}</h1>
        <p class="lead">{pausedBody()}</p>
        {#if pauseInfo && pauseInfo.done > 0}
          <div class="callout ok">{t('wizard.alreadyDone', { count: photoCount(pauseInfo.done) })}</div>
        {/if}
        {#if failureMessage && pauseInfo?.state !== 'paused_card' && pauseInfo?.state !== 'paused_drive' && pauseInfo?.state !== 'paused_full'}
          <div class="callout err" style="margin-top: 10px">{failureMessage}</div>
        {/if}
        <div class="wizard-foot" style="padding-left: 0; padding-right: 0">
          <button class="btn btn-secondary" onclick={finish}>{t('common.stop')}</button>
          <span class="push"></span>
          <button class="btn btn-primary btn-lg" disabled={jobBusy} onclick={resume}>
            {#if jobBusy}<span class="spinner" style="border-color: rgba(255, 255, 255, 0.4); border-top-color: #fff"></span>{/if}
            {t('common.retry')}
          </button>
        </div>
      {:else if step === 'done' && outcome}
        <div class="center" style="padding-top: 6px">
          <div class="done-mark" class:undone={!!undoReport} aria-hidden="true">{undoReport ? '↩' : '✓'}</div>
          {#if undoReport}
            <h1>{t('wizard.undoneTitle')}</h1>
            <p class="lead">{undoReport.removed === 1 ? t('wizard.undoneOne') : t('wizard.undoneMany', { n: undoReport.removed })}</p>
            <p class="meta">{t('wizard.cardUnchanged')}</p>
            <div class="done-actions">
              <button class="btn btn-primary btn-lg" onclick={finish}>{t('common.done')}</button>
            </div>
          {:else}
            <h1>{t('wizard.doneTitle')}</h1>
            <p class="lead">{doneSentence}</p>
            <p class="meta">{t('wizard.doneCardStays')}</p>
            {#if outcome.skipped > 0 || outcome.failed > 0}
              <p class="small muted" style="margin-top: 6px">
                {#if outcome.skipped > 0}{t('wizard.skipped', { n: outcome.skipped })}{/if}{#if outcome.skipped > 0 && outcome.failed > 0} · {/if}{#if outcome.failed > 0}{t('wizard.failed', { n: outcome.failed })}{/if}
              </p>
            {/if}
            <div class="done-actions">
              <button class="btn btn-primary btn-lg" disabled={ejecting} onclick={eject}>
                {#if ejecting}<span class="spinner" style="border-color: rgba(255, 255, 255, 0.4); border-top-color: #fff"></span>{/if}
                {t('wizard.ejectSafe')}
              </button>
              <button class="btn btn-secondary btn-lg" disabled={undoBusy || outcome.done === 0} onclick={undo}>
                {#if undoBusy}<span class="spinner"></span>{/if}
                {t('wizard.undo')}
              </button>
              <button class="btn btn-ghost" onclick={finish}>{t('common.done')}</button>
            </div>
          {/if}
        </div>
      {:else if step === 'ejected'}
        <div class="center" style="padding: 22px 0 10px">
          <div class="done-mark" aria-hidden="true">✓</div>
          <h1>{t('wizard.ejectedTitle')}</h1>
          <p class="lead">{t('wizard.ejectedBody')}</p>
          <div class="done-actions">
            <button class="btn btn-primary btn-lg" onclick={finish}>{t('common.done')}</button>
          </div>
        </div>
      {:else if step === 'eject_failed'}
        <h1>{t('wizard.ejectFailedTitle')}</h1>
        <div class="callout warn" style="margin-bottom: 12px">{ejectError ?? t('wizard.ejectFailedBody')}</div>
        <p class="meta">{t('wizard.photosSaved')}</p>
        <div class="wizard-foot" style="padding-left: 0; padding-right: 0">
          <button class="btn btn-secondary" onclick={finish}>{t('wizard.closeAnyway')}</button>
          <span class="push"></span>
          <button class="btn btn-primary btn-lg" disabled={ejecting} onclick={eject}>{t('common.retry')}</button>
        </div>
      {/if}
    </div>
  </div>
</div>

<style>
  .lead { font-size: 21px; font-weight: 600; color: var(--ink); margin: 4px 0 6px; }
  .meta { font-size: 16px; color: var(--muted); margin: 0 0 10px; }
  .samples { display: flex; gap: 10px; margin: 14px 0; flex-wrap: wrap; }
  .sample { width: 120px; height: 90px; border-radius: 12px; overflow: hidden; border: 2px solid var(--surface); box-shadow: var(--shadow-soft); background: #e9e5db; }

  /* virtualised pick grid */
  .pick-scroll { height: 430px; max-height: 46vh; overflow-y: auto; position: relative; border-radius: 12px; }
  .pick-canvas { position: relative; width: 100%; }
  .pick { position: absolute; border: 3px solid transparent; border-radius: 14px; padding: 0; overflow: hidden; background: #e9e5db; cursor: pointer; }
  .pick-img { position: absolute; inset: 0; display: block; transition: opacity 120ms ease, filter 120ms ease; }
  .pick-img.dim { opacity: 0.4; filter: grayscale(0.7); }
  .pick img { width: 100%; height: 100%; object-fit: cover; }
  .pick.selected { border-color: var(--primary); }
  .pick .check { position: absolute; top: 8px; left: 8px; width: 30px; height: 30px; border-radius: 50%; background: rgba(255, 255, 255, 0.92); border: 2px solid var(--border-strong); display: grid; place-items: center; font-weight: 800; color: transparent; font-size: 17px; }
  .pick.selected .check { background: var(--primary); border-color: var(--primary); color: #fff; }
  .pick .pick-label { position: absolute; left: 0; right: 0; bottom: 0; padding: 6px 8px; font-size: 13px; font-weight: 600; color: #fff; background: linear-gradient(to top, rgba(0, 0, 0, 0.65), rgba(0, 0, 0, 0)); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }

  /* map ("album") step */
  .choice-list { display: grid; grid-template-columns: repeat(3, 1fr); gap: 14px; }
  .choice { flex-direction: column; align-items: flex-start; gap: 8px; min-height: 150px; padding: 20px 20px; }
  .choice .tile-icon { font-size: 34px; margin: 0; }
  .choice-text { display: flex; flex-direction: column; gap: 2px; }
  .choice:disabled { opacity: 0.5; cursor: not-allowed; }
  .choice:not(:disabled):hover { border-color: var(--primary); }
  .scroll-tiles { max-height: 48vh; overflow-y: auto; padding: 4px; margin: 0 -4px; }

  .conflict-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; margin: 14px 0; }
  .conflict-card { background: var(--surface); border: 1px solid var(--border); border-radius: var(--radius-card); overflow: hidden; }
  .conflict-thumb { aspect-ratio: 4 / 3; background: #e9e5db; }
  .conflict-meta { display: flex; flex-direction: column; gap: 4px; padding: 12px 14px; align-items: flex-start; }
  .done-mark { width: 76px; height: 76px; margin: 0 auto 12px; border-radius: 50%; background: var(--success); color: #fff; display: grid; place-items: center; font-size: 40px; font-weight: 800; }
  .done-mark.undone { background: #8a7a3f; }
  .done-actions { display: flex; flex-wrap: wrap; gap: 12px; justify-content: center; margin-top: 20px; }
  .wizard-foot .btn .sub { display: block; font-size: 14px; font-weight: 500; opacity: 0.85; }
  .progress.indeterminate > span { width: 38%; animation: slide 1.2s ease-in-out infinite; }
  @keyframes slide { 0% { margin-left: -40%; } 100% { margin-left: 100%; } }
  @media (max-width: 760px) { .conflict-grid, .choice-list { grid-template-columns: 1fr; } }
  @media (max-width: 980px) and (min-width: 761px) { .choice-list { grid-template-columns: repeat(2, 1fr); } }
  .source-list { display: flex; flex-direction: column; gap: 10px; }
  .source-row { display: flex; align-items: center; gap: 14px; width: 100%; text-align: left; padding: 14px 16px; border-radius: 14px; border: 2px solid var(--line, #e3ded3); background: var(--surface, #fff); cursor: pointer; font: inherit; color: inherit; }
  .source-row:hover, .source-row:focus-visible { border-color: var(--primary, #2f6f73); }
  .source-row:focus-visible { outline: 3px solid var(--focus, #1d4ed8); outline-offset: 2px; }
  .source-icon { font-size: 26px; width: 40px; text-align: center; flex: none; }
  .source-main { display: flex; flex-direction: column; gap: 2px; flex: 1; min-width: 0; }
  .source-main strong { font-size: 18px; }
</style>
