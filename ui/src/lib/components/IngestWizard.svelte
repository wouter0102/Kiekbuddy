<script lang="ts">
  import Icon from './Icon.svelte';
  import { onDestroy, onMount, untrack } from 'svelte';
  import type { Backend, CardCount, CardScan, ConflictItem, ConnectedVolume, FolderNode, IngestPlan, PlanFolder, PlanIssue, RunOutcome, Settings, UndoReport } from '../types';
  import CardThumb from './CardThumb.svelte';
  import CheckProgress from './CheckProgress.svelte';
  import PhotoThumb from './PhotoThumb.svelte';
  import { isPhotoSource, photoCount, formatDate, formatGB, volumeDisplayName } from '../format';
  import { toast, errorMessage } from '../state/toasts.svelte';
  import { t, localizeError } from '../i18n.svelte';
  import { enterDialog, trapTabKey } from '../a11y';

  let {
    backend,
    resumeJobId = null,
    volumeId: initialVolumeId,
    volumes = [],
    settings = null,
    watching = $bindable(false),
    onDone,
  }: {
    backend: Backend;
    /** The card/drive to scan, or `null` to let the user pick the source first. */
    volumeId: string | null;
    resumeJobId?: string | null;
    volumes?: ConnectedVolume[];
    settings?: Settings | null;
    /** Whether a card or drive that is plugged in now matters here. */
    watching?: boolean;
    /** `viewJobId`: show the photos of this save. */
    onDone: (viewJobId?: string) => Promise<void> | void;
  } = $props();

  type Step = 'insert' | 'source' | 'scanning' | 'where' | 'which' | 'choose' | 'checking' | 'confirm' | 'folder' | 'folderPick' | 'folderNew' | 'conflicts' | 'conflict' | 'copying' | 'paused' | 'done' | 'ejected' | 'eject_failed';

  let step = $state<Step>('scanning');
  let activeId = $state<string | null>(initialVolumeId);
  let dialogEl = $state<HTMLElement | null>(null);
  let restoreFocus: (() => void) | null = null;

  onMount(() => {
    restoreFocus = enterDialog(dialogEl);
    // Counting a drive in the background would slow this down.
    void backend.hold_scan(true).catch(() => {});
  });

  onDestroy(() => {
    restoreFocus?.();
    stopReading();
    void backend.hold_scan(false).catch(() => {});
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
      v.volume.id === ingestId ? 0 : v.looks_like_card ? 2 : 1;
    return [...pool].sort(
      (a, b) => rank(a) - rank(b) || (a.volume.last_letter ?? 'Z').localeCompare(b.volume.last_letter ?? 'Z')
    );
  });
  const cards = $derived(volumes.filter((v) => v.online && v.looks_like_card));
  /** The user says the photos are not on a card. */
  let elsewhere = $state(false);
  const shownSources = $derived(elsewhere || cards.length === 0 ? sourceCandidates : cards);
  // Drives that were already there; anything new while waiting is the card.
  let before = new Set<string>();
  function askForCard() {
    before = new Set(volumes.filter((v) => v.online).map((v) => v.volume.id));
    step = 'insert';
  }
  $effect(() => {
    if (step !== 'insert') return;
    const found = cards[0] ?? volumes.find((v) => !before.has(v.volume.id) && isPhotoSource(v, settings));
    if (found) untrack(() => void load(found.volume.id));
  });
  $effect(() => {
    watching = step === 'insert' || step === 'source' || step === 'where';
  });

  let destinationId = $state<string | null>(null);
  /** The folder the user picked or named; `null` = folders by date. */
  let folder = $state<string | null>(null);
  const crumbs = (path: string) => path.split('/').join(' › ');

  // ---- picking an existing folder -------------------------------------------
  let browseAt = $state('');
  let browseList = $state<FolderNode[] | null>(null);
  let browseError = $state<string | null>(null);
  async function browse(path: string) {
    step = 'folderPick';
    browseAt = path;
    browseList = null;
    browseError = null;
    try {
      const found = await backend.browse_folders(destinationId ?? '', path || null);
      if (browseAt === path) browseList = found;
    } catch (e) {
      if (browseAt === path) browseError = errorMessage(e);
    }
  }
  function browseUp() {
    if (browseAt) void browse(browseAt.split('/').slice(0, -1).join('/'));
    else step = 'folder';
  }
  // ---- naming a new one ------------------------------------------------------
  let newParent = $state("Foto's");
  let newFrom = $state<'folder' | 'folderPick'>('folder');
  let newName = $state('');
  const newPath = $derived([newParent, newName.trim().replace(/[\\/]+/g, '-')].filter(Boolean).join('/'));
  function nameFolder(parent: string, from: 'folder' | 'folderPick') {
    newParent = parent;
    newFrom = from;
    newName = '';
    step = 'folderNew';
  }
  function useFolder(path: string | null) {
    folder = path;
    void goConfirm();
  }

  // ---- the folders on the last check ----------------------------------------
  const FEW = 3;
  let allFolders = $state(false);
  /** Folders under the folder they share: "Foto's › 2026 › juli" and its days. */
  const folderGroups = $derived.by(() => {
    const groups = new Map<string, PlanFolder[]>();
    const list = plan?.folders ?? [];
    for (const f of allFolders ? list : list.slice(0, FEW)) {
      const parent = f.path.split('/').slice(0, -1).join('/');
      groups.set(parent, [...(groups.get(parent) ?? []), f]);
    }
    return [...groups];
  });
  let destinationChoices = $derived.by<ConnectedVolume[]>(() => {
    const online = volumes.filter((v) => v.online && v.volume.id !== activeId);
    const pref = settings?.destination_volume_id;
    const rank = (v: ConnectedVolume) =>
      v.volume.id === pref ? 0 : v.looks_like_card ? 2 : 1;
    return [...online].sort((a, b) => rank(a) - rank(b) || sourceLabel(a).localeCompare(sourceLabel(b)));
  });
  const destination = $derived(volumes.find((v) => v.volume.id === destinationId) ?? null);
  const destinationName = $derived(destination ? volumeDisplayName(destination.volume, t('common.driveFallback')) : '');
  const source = $derived(volumes.find((v) => v.volume.id === activeId) ?? null);
  const sourceIsCard = $derived(source?.looks_like_card ?? true);
  const sourceName = $derived(
    sourceIsCard || !source ? t('wizard.theCard') : volumeDisplayName(source.volume, t('common.driveFallback')),
  );
  function chooseSource(id: string) {
    void load(id);
  }
  function chooseDestination(id: string) {
    if (id !== destinationId) folder = null;
    destinationId = id;
    step = 'which';
  }
  function sourceLabel(cv: ConnectedVolume): string {
    const name = volumeDisplayName(cv.volume, t('common.driveFallback'));
    return `${name}${cv.volume.last_letter ? ` (${cv.volume.last_letter}:)` : ''}`;
  }
  function sourceKind(cv: ConnectedVolume): string {
    // Every normal drive (internal or external/removable hardware) is simply a
    // drive; only a camera card with DCIM gets the card/new-photos treatment.
    return cv.looks_like_card ? t('wizard.sourceKindCard') : t('wizard.sourceKindDrive');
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
  function otherSource() {
    stopReading();
    elsewhere = true;
    scanError = null;
    step = 'source';
  }
  let count = $state<CardCount | null>(null);
  let scan = $state<CardScan | null>(null);
  let scanError = $state<string | null>(null);
  let selected = $state<Set<string>>(new Set());

  let plan = $state<IngestPlan | null>(null);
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

  let helpOpen = $state(false);
  // The explanation belongs to one question.
  $effect(() => {
    void step;
    helpOpen = false;
  });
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

  const STEPS = ['wizard.stepFrom', 'wizard.stepTo', 'wizard.stepPhotos', 'wizard.stepCheck'] as const;
  let stepIndex = $derived.by(() => {
    switch (step) {
      case 'insert':
      case 'source':
      case 'scanning':
        return 0;
      case 'where':
        // Nothing to save from here: that is still about the first step.
        return scanError || count?.photos === 0 ? 0 : 1;
      case 'which':
      case 'choose':
        return 2;
      case 'checking':
      case 'confirm':
      case 'folder':
      case 'folderPick':
      case 'folderNew':
      case 'conflicts':
      case 'conflict':
        return 3;
      default:
        return STEPS.length;
    }
  });

  let chosenCount = $derived(selected.size);
  let currentConflict = $derived<ConflictItem | null>(plan && plan.conflicts.length ? plan.conflicts[conflictIdx] ?? null : null);
  let canLeave = $derived(step !== 'copying');
  /** Help that fits the question on the screen. */
  const helpText = $derived(
    step === 'insert' || step === 'source'
      ? t('wizard.helpSource')
      : step === 'where'
        ? t('wizard.helpWhere')
        : step === 'which'
          ? t('wizard.helpWhich')
          : step === 'folder' || step === 'folderPick' || step === 'folderNew'
            ? t('wizard.helpFolder')
          : t('wizard.helpSafe'),
  );

  const onSourceText = $derived.by(() => {
    const n = photoCount(count?.photos ?? 0);
    return sourceIsCard ? t('wizard.onCard', { count: n }) : t('wizard.onDrive', { count: n, name: sourceName });
  });
  let doneSentence = $derived.by(() => {
    if (!outcome) return '';
    if (outcome.done === 0 && outcome.failed === 0) return t('wizard.doneHadAll');
    const n = photoCount(outcome.done);
    if (destinationName && folder) return t('wizard.doneInFolder', { count: n, name: destinationName, folder: folder.split('/').pop() ?? folder });
    return destinationName ? t('wizard.doneOnDrive', { count: n, name: destinationName }) : t('wizard.doneSaved', { count: n });
  });

  onMount(() => {
    if (resumeJobId) {
      // Finishing an earlier import: no new scan, straight to copying.
      activeId = initialVolumeId;
      jobId = resumeJobId;
      step = 'copying';
      void runJob(resumeJobId);
    } else if (initialVolumeId) void load(initialVolumeId);
    else if (cards.length === 1) void load(cards[0].volume.id);
    else if (cards.length > 1) step = 'source';
    else askForCard();
  });

  // The dates are read while the user decides where the photos go. A newer
  // reading makes an older one count for nothing.
  let reading: Promise<boolean> | null = null;
  let run = 0;
  let busyReading = false;
  function stopReading() {
    run++;
    if (busyReading) void backend.task_stop().catch(() => {});
    busyReading = false;
  }

  async function load(id: string) {
    stopReading();
    const mine = run;
    activeId = id;
    destinationId = null;
    folder = null;
    step = 'scanning';
    scanError = null;
    scan = null;
    count = null;
    viaAll = false;
    selected = new Set();
    busyReading = true;
    try {
      const found = await backend.card_count(id);
      if (mine !== run) return;
      count = found;
      step = 'where';
      reading = readDates(id, mine);
    } catch (e) {
      if (mine !== run) return;
      busyReading = false;
      scanError = errorMessage(e);
      step = 'where';
    }
  }

  async function readDates(id: string, mine: number): Promise<boolean> {
    try {
      const found = await backend.card_scan(id);
      if (mine !== run) return false;
      scan = found;
      return true;
    } catch (e) {
      if (mine === run) {
        scanError = errorMessage(e);
        step = 'where';
      }
      return false;
    } finally {
      if (mine === run) busyReading = false;
    }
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

  let viaAll = $state(false);
  async function copyAll() {
    viaAll = true;
    step = 'checking';
    if (!(await reading) || step !== 'checking') return;
    selectAll();
    await goConfirm();
  }
  function chooseSome() {
    if (viaAll) selectNone();
    viaAll = false;
    goChoose();
  }

  async function goConfirm() {
    if (chosenCount === 0) return;
    const mine = ++run;
    step = 'checking';
    planError = null;
    busyReading = true;
    try {
      const made = await backend.plan_ingest(sourceId(), [...selected], null, destinationId, folder);
      if (mine !== run) return;
      plan = made;
      conflictIdx = 0;
      keepDups = [];
      allFolders = false;
    } catch (e) {
      if (mine !== run) return;
      plan = null;
      planError = errorMessage(e);
    }
    busyReading = false;
    step = 'confirm';
  }
  function backFromChecking() {
    // Reading the card goes on; only comparing the photos stops.
    if (scan) stopReading();
    step = viaAll ? 'which' : 'choose';
  }

  function onConfirmClick() {
    if (!plan || !plan.can_start) return;
    if (plan.conflicts.length > 0) {
      conflictIdx = 0;
      step = plan.conflicts.length > 1 ? 'conflicts' : 'conflict';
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

  /** Skip every remaining photo that is already saved. */
  function skipAll() {
    if (!plan) return;
    conflictIdx = plan.conflicts.length;
    void startCopy();
  }

  async function startCopy() {
    if (!plan) return;
    undoReport = null;
    copyDone = 0;
    copyTotal = chosenCount;
    step = 'copying';
    jobBusy = true;
    try {
      const job = await backend.start_ingest(sourceId(), [...selected], null, keepDups, destinationId, folder);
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
        const p = await backend.job_progress(id);
        copyTotal = p.total;
        copyDone = p.done + p.skipped + p.failed;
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
    if (jobBusy) return;
    // Without a job the start itself failed, so start again.
    if (jobId) void runJob(jobId);
    else void startCopy();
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
  async function viewSaved() {
    await onDone(jobId ?? undefined);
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

{#snippet unreadableWarning()}
  {#if scan && scan.unreadable.length > 0}
    <div class="callout err" role="alert" style="margin: 12px 0">
      <strong>{t('wizard.unreadable', { n: scan.unreadable.length })}</strong>
      <ul class="small">
        {#each scan.unreadable.slice(0, 5) as name, i (i)}<li>{name}</li>{/each}
      </ul>
    </div>
  {/if}
{/snippet}

{#snippet driveRow(cv: ConnectedVolume, choose: (id: string) => void, kind: string, usual: boolean)}
  <button class="source-row" onclick={() => choose(cv.volume.id)}>
    <span class="source-icon" aria-hidden="true"><Icon name={cv.looks_like_card ? 'card' : 'drive'} size={28} /></span>
    <span class="source-main">
      <strong>{sourceLabel(cv)}</strong>
      <span class="small muted">{[kind, cv.volume.capacity_bytes > 0 ? t('wizard.sourceFree', { size: formatGB(cv.volume.free_bytes) }) : ''].filter(Boolean).join(' · ')}</span>
    </span>
    {#if usual}<span class="badge neutral">{t('wizard.ingestBadge')}</span>{/if}
    <span aria-hidden="true"><Icon name="right" size={24} /></span>
  </button>
{/snippet}

<svelte:window onkeydown={onDialogKey} />

<div class="overlay">
  <div class="wizard" bind:this={dialogEl} tabindex="-1" role="dialog" aria-modal="true" aria-label={t('wizard.aria')}>
    <div class="wizard-head">
      <div class="steps">
        {#if stepIndex < STEPS.length}
          <p class="step-now">{t('wizard.stepOf', { n: stepIndex + 1, total: STEPS.length })}: <strong>{t(STEPS[stepIndex])}</strong></p>
        {/if}
        <ol>
          {#each STEPS as key, i (key)}
            <li class:done={i < stepIndex} class:now={i === stepIndex} aria-current={i === stepIndex ? 'step' : undefined}>
              <span class="step-nr">{#if i < stepIndex}<Icon name="check" size={18} />{:else}{i + 1}{/if}</span>
              <span>{t(key)}</span>
            </li>
          {/each}
        </ol>
      </div>
      {#if canLeave && step !== 'done' && step !== 'ejected'}
        <button class="btn btn-ghost btn-sm" aria-expanded={helpOpen} onclick={() => (helpOpen = !helpOpen)}>{helpOpen ? t('wizard.helpClose') : t('app.dontKnow')}</button>
      {/if}
    </div>

    <div class="wizard-body">
      {#if helpOpen && canLeave}
        <div class="callout info" role="status" style="margin-bottom: 14px">
          <p>{helpText}</p>
          <p>{settings?.worker_name ? t('wizard.helpAsk', { name: settings.worker_name }) : t('wizard.helpAskSomeone')}</p>
        </div>
      {/if}
      {#if step === 'insert'}
        <div class="center" style="padding: 18px 0">
          <div class="big-icon" aria-hidden="true"><Icon name="card" size={52} /></div>
          <h1>{t('wizard.insertTitle')}</h1>
          <p class="meta" role="status">{t('wizard.insertSub')}</p>
        </div>
        <div class="wizard-foot flat">
          <button class="btn btn-ghost" onclick={finish}>{t('common.notNow')}</button>
          <span class="push"></span>
          <button class="btn btn-secondary" onclick={otherSource}>{t('wizard.elsewhere')}</button>
        </div>
      {:else if step === 'source'}
        <h1>{t('wizard.sourceTitle')}</h1>
        <p class="meta">{t('wizard.sourceSub')}</p>
        {#if shownSources.length === 0}
          <div class="callout warn">{t('wizard.sourceNone')}</div>
        {:else}
          <div class="source-list">
            {#each shownSources as cv (cv.volume.id)}
              {@render driveRow(cv, chooseSource, sourceKind(cv), settings?.ingest_volume_id === cv.volume.id)}
            {/each}
          </div>
        {/if}
        <div class="wizard-foot flat">
          <button class="btn btn-ghost" onclick={finish}>{t('common.notNow')}</button>
          <span class="push"></span>
          {#if !elsewhere && cards.length > 0}
            <button class="btn btn-secondary" onclick={otherSource}>{t('wizard.elsewhere')}</button>
          {/if}
        </div>
      {:else if step === 'scanning'}
        <div class="center" style="padding: 30px 0">
          <span class="spinner" style="width: 30px; height: 30px"></span>
          <h1 style="margin-top: 14px">{t('wizard.looking')}</h1>
        </div>
        <div class="wizard-foot flat">
          <button class="btn btn-secondary" onclick={finish}>{t('common.stop')}</button>
        </div>
      {:else if step === 'where'}
        {#if scanError}
          <h1>{t('wizard.cardReadErrorTitle')}</h1>
          <div class="callout warn">{t('wizard.cardReadErrorBody')}</div>
          <div class="wizard-foot flat">
            <button class="btn btn-secondary" onclick={finish}>{t('common.close')}</button>
            <span class="push"></span>
            <button class="btn btn-primary btn-lg" onclick={() => load(sourceId())}>{t('common.retry')}</button>
          </div>
        {:else if count && count.photos === 0}
          <h1>{sourceIsCard ? t('wizard.emptyCard') : t('wizard.emptyDrive', { name: sourceName })}</h1>
          <div class="wizard-foot flat">
            <button class="btn btn-secondary" onclick={finish}>{t('common.close')}</button>
            <span class="push"></span>
            <button class="btn btn-secondary" onclick={otherSource}>{t('wizard.elsewhere')}</button>
          </div>
        {:else if count}
          <h1>{t('wizard.whereTitle')}</h1>
          <p class="meta">{onSourceText}</p>
          {@render unreadableWarning()}
          {#if destinationChoices.length === 0}
            <div class="callout warn" role="status">{t('wizard.destinationNone')}</div>
          {:else}
            <div class="source-list">
              {#each destinationChoices as cv (cv.volume.id)}
                {@render driveRow(cv, chooseDestination, '', settings?.destination_volume_id === cv.volume.id)}
              {/each}
            </div>
          {/if}
          <div class="wizard-foot flat">
            <button class="btn btn-secondary" onclick={otherSource}>{t('common.back')}</button>
            <span class="push"></span>
            <button class="btn btn-ghost" onclick={finish}>{t('common.notNow')}</button>
          </div>
        {/if}
      {:else if step === 'which'}
        <h1>{t('wizard.whichTitle')}</h1>
        {#if count}
          <div class="samples" aria-hidden="true">
            {#each count.samples as rel (rel)}
              <div class="sample"><CardThumb backend={backend} volumeId={sourceId()} relPath={rel} alt="" /></div>
            {/each}
          </div>
        {/if}
        <div class="source-list">
          <button class="source-row" onclick={copyAll}>
            <span class="source-icon" aria-hidden="true"><Icon name="photos" size={28} /></span>
            <span class="source-main"><strong>{t('wizard.whichAll', { n: count?.photos ?? 0 })}</strong><span class="small muted">{t('wizard.whichAllSub')}</span></span>
            <span aria-hidden="true"><Icon name="right" size={24} /></span>
          </button>
          <button class="source-row" onclick={chooseSome}>
            <span class="source-icon" aria-hidden="true"><Icon name="select" size={28} /></span>
            <span class="source-main"><strong>{t('wizard.whichSome')}</strong><span class="small muted">{t('wizard.whichSomeSub')}</span></span>
            <span aria-hidden="true"><Icon name="right" size={24} /></span>
          </button>
        </div>
        <div class="wizard-foot flat">
          <button class="btn btn-secondary" onclick={() => (step = 'where')}>{t('common.back')}</button>
        </div>
      {:else if step === 'checking' || (step === 'choose' && !scan)}
        <CheckProgress {backend} label={scan ? t('wizard.checkingKnown') : t('wizard.readingPhotos')} />
        <div class="wizard-foot flat">
          <button class="btn btn-secondary" onclick={() => (step === 'choose' ? (step = 'which') : backFromChecking())}>{t('common.back')}</button>
        </div>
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
                <span class="check" aria-hidden="true"><Icon name="check" /></span>
                <span class="pick-label">{#if p.is_video}<Icon name="play" /> {/if}{p.taken_local ? formatDate(p.taken_local) : t('common.noDate')}</span>
              </button>
            {/each}
          </div>
        </div>
        <div class="wizard-foot flat">
          <button class="btn btn-secondary" onclick={() => (step = 'which')}>{t('common.back')}</button>
          <span class="push"></span>
          <button class="btn btn-primary btn-lg" disabled={chosenCount === 0} onclick={goConfirm}>{t('common.next')}</button>
        </div>
      {:else if step === 'confirm'}
        <h1>{t('wizard.confirmTitle')}</h1>
        {#if planError}
          <div class="callout err">{planError}</div>
          <div class="wizard-foot flat">
            <button class="btn btn-secondary" onclick={() => (step = viaAll ? 'which' : 'choose')}>{t('common.back')}</button>
          </div>
        {:else if plan}
          {@render unreadableWarning()}
          <ol class="check-list">
            <li>
              <span class="step-nr" aria-hidden="true">1</span>
              <div class="check-main">
                <span class="check-label">{t('wizard.stepFrom')}</span>
                <strong>{sourceName}</strong>
                <span class="small muted">{t('wizard.cardKeeps')}</span>
              </div>
            </li>
            <li>
              <span class="step-nr" aria-hidden="true">2</span>
              <div class="check-main">
                <span class="check-label">{t('wizard.stepTo')}</span>
                <strong>{destinationName}</strong>
                {#if plan.folders.length > 0}
                  <span>{plan.folders.length === 1 ? t('wizard.foldersOne') : t('wizard.foldersMany', { n: plan.folders.length })}:</span>
                  {#each folderGroups as [parent, list] (parent)}
                    <div class="folder-parent">{crumbs([destinationName, parent].filter(Boolean).join('/'))}</div>
                    <ul class="list-reset">
                      {#each list as f (f.path)}
                        <li class="folder-row">
                          <Icon name="folder" size={24} />
                          <strong>{f.path.split('/').pop()}</strong>
                          <span class="small muted">{photoCount(f.photos)}</span>
                          <span class="push"></span>
                          <span class="small muted">{f.exists ? t('wizard.folderExists') : t('wizard.folderMade')}</span>
                        </li>
                      {/each}
                    </ul>
                  {/each}
                  <div class="row wrap" style="gap: 10px; margin-top: 6px">
                    {#if plan.folders.length > FEW && !allFolders}
                      <button type="button" class="btn btn-secondary btn-sm" onclick={() => (allFolders = true)}>{t('wizard.allFolders', { n: plan.folders.length })}</button>
                    {/if}
                    <button type="button" class="btn btn-secondary btn-sm" onclick={() => (step = 'folder')}><Icon name="folder" /> {t('wizard.otherFolder')}</button>
                  </div>
                {/if}
              </div>
            </li>
            <li>
              <span class="step-nr" aria-hidden="true">3</span>
              <div class="check-main">
                <span class="check-label">{t('wizard.stepPhotos')}</span>
                <strong>{photoCount(plan.selected_count)}</strong>
                {#if plan.conflicts.length > 0}
                  <span class="small muted">{plan.conflicts.length === 1 ? t('wizard.conflictOne') : t('wizard.conflictMany', { n: plan.conflicts.length })}</span>
                {/if}
              </div>
            </li>
          </ol>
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
          <div class="wizard-foot flat stay">
            <button class="btn btn-secondary" onclick={() => (step = viaAll ? 'which' : 'choose')}>{t('common.back')}</button>
            <span class="push"></span>
            {#if plan.can_start}
              <button class="btn btn-primary btn-lg" onclick={onConfirmClick}>{t('wizard.yesPut')}</button>
            {:else}
              <button class="btn btn-secondary btn-lg" onclick={finish}>{t('common.close')}</button>
            {/if}
          </div>
        {/if}
      {:else if step === 'folder'}
        <h1>{t('wizard.folderTitle')}</h1>
        <div class="source-list">
          <button class="source-row" onclick={() => useFolder(null)}>
            <span class="source-icon" aria-hidden="true"><Icon name="calendar" size={28} /></span>
            <span class="source-main"><strong>{t('wizard.folderByDate')}</strong><span class="small muted">{t('wizard.folderByDateSub')}</span></span>
            <span aria-hidden="true"><Icon name="right" size={24} /></span>
          </button>
          <button class="source-row" onclick={() => browse('')}>
            <span class="source-icon" aria-hidden="true"><Icon name="folder" size={28} /></span>
            <span class="source-main"><strong>{t('wizard.folderExisting')}</strong><span class="small muted">{t('wizard.folderExistingSub', { name: destinationName })}</span></span>
            <span aria-hidden="true"><Icon name="right" size={24} /></span>
          </button>
          <button class="source-row" onclick={() => nameFolder("Foto's", 'folder')}>
            <span class="source-icon" aria-hidden="true"><Icon name="folderNew" size={28} /></span>
            <span class="source-main"><strong>{t('wizard.folderNew')}</strong><span class="small muted">{t('wizard.folderNewSub')}</span></span>
            <span aria-hidden="true"><Icon name="right" size={24} /></span>
          </button>
        </div>
        <div class="wizard-foot flat">
          <button class="btn btn-secondary" onclick={() => (step = 'confirm')}>{t('common.back')}</button>
        </div>
      {:else if step === 'folderPick'}
        <h1>{browseAt ? browseAt.split('/').pop() : t('wizard.pickTitle')}</h1>
        <p class="meta">{crumbs([destinationName, browseAt].filter(Boolean).join('/'))}</p>
        {#if browseError}
          <div class="callout err" role="alert">{browseError}</div>
        {:else if !browseList}
          <div class="center" style="padding: 20px 0"><span class="spinner"></span></div>
        {:else if browseList.length === 0}
          <p class="meta">{browseAt ? t('wizard.pickNoneInside') : t('wizard.pickNone')}</p>
        {:else}
          <div class="source-list folder-list">
            {#each browseList as f (f.rel_path)}
              <button class="source-row" onclick={() => browse(f.rel_path)}>
                <span class="source-icon" aria-hidden="true"><Icon name="folder" size={26} /></span>
                <span class="source-main"><strong>{f.name}</strong></span>
                <span aria-hidden="true"><Icon name="right" size={24} /></span>
              </button>
            {/each}
          </div>
        {/if}
        <div class="wizard-foot flat">
          <button class="btn btn-secondary" onclick={browseUp}>{t('common.back')}</button>
          <span class="push"></span>
          {#if browseList}
            <button class="btn btn-secondary" onclick={() => nameFolder(browseAt, 'folderPick')}><Icon name="folderNew" /> {t('wizard.newHere')}</button>
          {/if}
          {#if browseAt && !browseError}
            <button class="btn btn-primary btn-lg" onclick={() => useFolder(browseAt)}>{t('wizard.pickThis')}</button>
          {/if}
        </div>
      {:else if step === 'folderNew'}
        <h1>{t('wizard.newTitle')}</h1>
        <form onsubmit={(e) => { e.preventDefault(); if (newName.trim()) useFolder(newPath); }}>
          <label class="field">
            <span>{t('wizard.folderOnDrive')}</span>
            <input class="input" bind:value={newName} placeholder={t('wizard.newPlaceholder')} />
          </label>
          <p class="meta" style="margin-top: 14px">{t('wizard.newWhere')}</p>
          <p class="lead">{crumbs([destinationName, newParent].filter(Boolean).join('/'))} › {newName.trim() ? newPath.split('/').pop() : '…'}</p>
          <div class="wizard-foot flat">
            <button type="button" class="btn btn-secondary" onclick={() => (step = newFrom)}>{t('common.back')}</button>
            <span class="push"></span>
            <button type="submit" class="btn btn-primary btn-lg" disabled={!newName.trim()}>{t('common.next')}</button>
          </div>
        </form>
      {:else if step === 'conflicts' && plan}
        <h1>{t('wizard.conflictsTitle', { n: plan.conflicts.length })}</h1>
        <p class="lead">{t('wizard.conflictsSub')}</p>
        <div class="wizard-foot flat">
          <button class="btn btn-secondary" onclick={() => (step = 'confirm')}>{t('common.back')}</button>
          <span class="push"></span>
          <button class="btn btn-secondary btn-lg" onclick={() => (step = 'conflict')}>{t('wizard.conflictsEach')}</button>
          <button class="btn btn-primary btn-lg" onclick={skipAll}>{t('wizard.conflictsSkip')}</button>
        </div>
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
        <div class="wizard-foot flat">
          <button class="btn btn-primary btn-lg" onclick={() => decideConflict(false)}>
            {t('wizard.skip')} <span class="sub">{t('wizard.skipSub')}</span>
          </button>
          <button class="btn btn-secondary btn-lg" onclick={() => decideConflict(true)}>
            {t('wizard.keep')} <span class="sub">{t('wizard.keepSub')}</span>
          </button>
          {#if (plan?.conflicts.length ?? 0) - conflictIdx > 1}
            <button class="btn btn-secondary btn-lg" onclick={skipAll}>
              {t('wizard.skipAll', { n: (plan?.conflicts.length ?? 0) - conflictIdx })}
            </button>
          {/if}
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
        {#if pauseInfo && pauseInfo.failed_files.length > 0}
          <div class="callout err" role="alert" style="margin-top: 10px">
            <strong>{t('wizard.notCopied', { n: pauseInfo.failed_files.length })}</strong>
            <ul class="small">
              {#each pauseInfo.failed_files.slice(0, 5) as name (name)}<li>{name}</li>{/each}
            </ul>
          </div>
        {/if}
        {#if failureMessage && failureMessage !== pausedBody() && pauseInfo?.state !== 'paused_card' && pauseInfo?.state !== 'paused_drive' && pauseInfo?.state !== 'paused_full'}
          <div class="callout err" style="margin-top: 10px">{failureMessage}</div>
        {/if}
        <div class="wizard-foot flat">
          <button class="btn btn-secondary" onclick={finish}>{t('common.stop')}</button>
          <span class="push"></span>
          <button class="btn btn-primary btn-lg" disabled={jobBusy} onclick={resume}>
            {#if jobBusy}<span class="spinner" style="border-color: rgba(255, 255, 255, 0.4); border-top-color: #fff"></span>{/if}
            {t('common.retry')}
          </button>
        </div>
      {:else if step === 'done' && outcome}
        {@render unreadableWarning()}
        <div class="center" style="padding-top: 6px">
          <div class="done-mark" class:undone={!!undoReport} aria-hidden="true"><Icon name={undoReport ? 'undo' : 'check'} size={40} /></div>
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
            {#if sourceIsCard}<p class="meta">{t('wizard.doneCardStays')}</p>{/if}
            {#if outcome.skipped > 0 || outcome.failed > 0}
              <p class="small muted" style="margin-top: 6px">
                {#if outcome.skipped > 0}{t('wizard.skipped', { n: outcome.skipped })}{/if}{#if outcome.skipped > 0 && outcome.failed > 0} · {/if}{#if outcome.failed > 0}{t('wizard.failed', { n: outcome.failed })}{/if}
              </p>
            {/if}
            <div class="done-actions">
              {#if outcome.done > 0}
                <button class="btn btn-primary btn-lg" onclick={viewSaved}>{t('wizard.viewSaved')}</button>
              {/if}
              {#if source?.looks_like_card || source?.volume.is_removable}
                <button class="btn btn-secondary btn-lg" disabled={ejecting} onclick={eject}>
                  {#if ejecting}<span class="spinner"></span>{/if}
                  {t('wizard.ejectSafe')}
                </button>
              {/if}
              <button class="btn btn-secondary btn-lg" onclick={finish}>{t('common.done')}</button>
            </div>
            {#if outcome.done > 0}
              <button class="btn btn-ghost" style="margin-top: 10px" disabled={undoBusy} onclick={undo}>
                {#if undoBusy}<span class="spinner"></span>{/if}
                {t('wizard.undo')}
              </button>
            {/if}
          {/if}
        </div>
      {:else if step === 'ejected'}
        <div class="center" style="padding: 22px 0 10px">
          <div class="done-mark" aria-hidden="true"><Icon name="check" size={40} /></div>
          <h1>{t('wizard.ejectedTitle')}</h1>
          <p class="lead">{t('wizard.ejectedBody')}</p>
          <div class="done-actions">
            {#if jobId && (outcome?.done ?? 0) > 0}
              <button class="btn btn-primary btn-lg" onclick={viewSaved}>{t('wizard.viewSaved')}</button>
            {/if}
            <button class="btn btn-secondary btn-lg" onclick={finish}>{t('common.done')}</button>
          </div>
        </div>
      {:else if step === 'eject_failed'}
        <h1>{t('wizard.ejectFailedTitle')}</h1>
        <div class="callout warn" style="margin-bottom: 12px">{ejectError ?? t('wizard.ejectFailedBody')}</div>
        <p class="meta">{t('wizard.photosSaved')}</p>
        <div class="wizard-foot flat">
          <button class="btn btn-secondary" onclick={finish}>{t('wizard.closeAnyway')}</button>
          <span class="push"></span>
          <button class="btn btn-primary btn-lg" disabled={ejecting} onclick={eject}>{t('common.retry')}</button>
        </div>
      {/if}
    </div>
  </div>
</div>

<style>
  .flat { padding-left: 0; padding-right: 0; }
  /* The way on is always in view, however long the list above it. */
  .stay { position: sticky; bottom: 0; z-index: 2; background: var(--bg); border-top: 1px solid var(--border); }
  .big-icon { width: 104px; height: 104px; margin: 0 auto 16px; border-radius: 28px; background: var(--primary-soft); color: var(--primary); display: grid; place-items: center; }
  .steps { flex: 1; min-width: 0; }
  .steps ol { display: flex; flex-wrap: wrap; gap: 8px 22px; margin: 0; padding: 0; list-style: none; }
  .steps li { display: flex; align-items: center; gap: 8px; font-size: 16px; color: var(--muted); }
  .steps li.now { color: var(--ink); font-weight: 700; }
  .step-nr { width: 30px; height: 30px; flex: none; display: grid; place-items: center; border-radius: 50%; border: 2px solid var(--border-strong); background: var(--surface); font-size: 16px; font-weight: 700; }
  .steps .now .step-nr { background: var(--primary); border-color: var(--primary); color: #fff; }
  .steps .done .step-nr { background: var(--primary-soft); border-color: var(--primary); color: var(--primary); }
  .step-now { display: none; margin: 0; font-size: 17px; }
  @media (max-width: 760px) {
    .steps ol { display: none; }
    .step-now { display: block; }
  }
  .check-list { list-style: none; margin: 14px 0; padding: 0 20px; background: var(--surface); border: 1px solid var(--border); border-radius: var(--radius-card); }
  .check-list > li { display: flex; gap: 14px; padding: 14px 0; }
  .check-list > li + li { border-top: 1px solid var(--border); }
  .check-main { display: flex; flex-direction: column; gap: 2px; flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .check-main > strong { font-size: 20px; }
  .check-label { color: var(--muted); font-size: 16px; }
  .folder-parent { margin: 6px 0 0; color: var(--muted); font-size: 16px; }
  .folder-row { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; padding: 7px 0 7px 14px; }
  .folder-list { max-height: 44vh; overflow-y: auto; padding: 4px; }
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
