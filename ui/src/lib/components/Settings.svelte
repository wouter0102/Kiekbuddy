<script lang="ts">
  import Icon from './Icon.svelte';
  import { onMount, untrack } from 'svelte';
  import type { Backend, ConnectedVolume, LibraryOverview, Question, Settings, UpdateInfo } from '../types';
  import { formatGB, photoCount, volumeDisplayName, volumeLabel, folderExample } from '../format';
  import { toast, errorMessage } from '../state/toasts.svelte';
  import { t, localeTag, setLocale, getLocale } from '../i18n.svelte';
  import FolderTree from './FolderTree.svelte';
  import History from './History.svelte';
  import { indexing, startIndexing, scanStatusText, scanSummaryText } from '../state/indexing.svelte';

  let {
    backend,
    settings,
    overview,
    onChanged,
    initialTab = 'general',
  }: {
    backend: Backend;
    settings: Settings | null;
    overview: LibraryOverview | null;
    onChanged: () => Promise<void> | void;
    initialTab?: 'general' | 'locations' | 'updates';
  } = $props();

  function cloneRoots(r: Record<string, string[]> | undefined): Record<string, string[]> {
    const out: Record<string, string[]> = {};
    for (const [k, v] of Object.entries(r ?? {})) out[k] = [...v];
    return out;
  }

  function defaultForm(): Settings {
    return {
      worker_name: '', language: 'en', worker_email: '', slideshow_seconds: 5, slideshow_loop: true, viewer_filmstrip: false,
      autostart: true, index_roots: [], inbox_name: getLocale() === 'nl' ? "Nieuwe foto's" : 'New photos',
      index_volumes: [], index_roots_by_volume: {}, destination_volume_id: null, ingest_volume_id: null,
      folder_structure: 'year-monthname-day', folder_template: "Foto's/YYYY/MMMM/DD MMMM YYYY",
    };
  }

  // ---- PIN gate -------------------------------------------------------------
  let pinSet = $state<boolean | null>(null);
  let unlocked = $state(false);
  let pinInput = $state('');
  let pinError = $state<string | null>(null);
  let pinBusy = $state(false);
  let pinField = $state<HTMLInputElement | null>(null);

  $effect(() => {
    if (pinSet === true && !unlocked) {
      queueMicrotask(() => pinField?.focus());
    }
  });

  function onPinInput(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const digits = el.value.replace(/\D/g, '').slice(0, 8);
    pinInput = digits;
    if (el.value !== digits) el.value = digits;
    pinError = null;
  }

  onMount(async () => {
    backend.app_version().then((v) => (appVersion = v)).catch(() => {});
    try {
      pinSet = await backend.pin_is_set();
      unlocked = !pinSet;
    } catch (e) {
      pinSet = false;
      unlocked = true;
      pinError = errorMessage(e);
    }
  });

  function inboxDefault(lang: string): string {
    return lang === 'nl' ? "Nieuwe foto's" : 'New photos';
  }
  const INBOX_DEFAULTS = ["Nieuwe foto's", 'New photos'];
  function normalizeInboxName(name: string | null | undefined, lang: string): string {
    const n = name ?? '';
    return !n.trim() || INBOX_DEFAULTS.includes(n) ? inboxDefault(lang) : n;
  }

  async function submitPin() {
    if (!pinInput || pinBusy) return;
    pinBusy = true;
    pinError = null;
    try {
      await backend.verify_pin(pinInput);
      unlocked = true;
      pinInput = '';
    } catch (e) {
      pinError = e && typeof e === 'object' && 'code' in e && (e as { code: string }).code === 'pin_locked'
        ? errorMessage(e)
        : t('settings.pinWrong');
      pinInput = '';
    } finally {
      pinBusy = false;
    }
  }

  // ---- Forms (general settings + simple "Locaties" setup) ----------------------
  let form = $state<Settings>(defaultForm());
  let formLoaded = $state(false);

  // Locations state
  type LocMode = 'whole' | 'folders';
  let locVolumes = $state<string[]>([]);
  let locRoots = $state<Record<string, string[]>>({});
  let locModes = $state<Record<string, LocMode>>({});
  let locDest = $state<string | null>(null);
  let locIngest = $state<string | null>(null);
  let locBusy = $state(false);
  let locStatus = $state<string | null>(null);
  let settingsTab = $state<'general' | 'saving' | 'locations' | 'drives' | 'help' | 'updates' | 'activity' | 'pin'>(initialTab);

  function modesFrom(volumes: string[], roots: Record<string, string[]>): Record<string, LocMode> {
    const out: Record<string, LocMode> = {};
    for (const id of volumes) out[id] = (roots[id]?.length ?? 0) > 0 ? 'folders' : 'whole';
    return out;
  }

  $effect(() => {
    if (settings && !formLoaded) {
      const s = settings;
      form = {
        ...defaultForm(),
        ...s,
        inbox_name: normalizeInboxName(s.inbox_name, s.language ?? 'en'),
        index_roots: [...(s.index_roots ?? [])],
        index_volumes: [...(s.index_volumes ?? [])],
        index_roots_by_volume: cloneRoots(s.index_roots_by_volume),
        ingest_volume_id: s.ingest_volume_id ?? null,
      };
      locVolumes = [...form.index_volumes];
      locRoots = cloneRoots(form.index_roots_by_volume);
      locModes = modesFrom(locVolumes, locRoots);
      locDest = form.destination_volume_id;
      locIngest = form.ingest_volume_id;
      formLoaded = true;
    }
  });

  let allVolumes = $derived<ConnectedVolume[]>(overview?.volumes ?? []);
  // Every drive can hold photos and be a destination — including external USB
  // hard drives that happen to contain a DCIM folder (don't hide them as cards).
  let dataDrives = $derived(allVolumes);
  let ingestOptions = $derived(allVolumes.filter((v) => v.volume.id !== locDest));

  function volName(cv: ConnectedVolume): string {
    return volumeDisplayName(cv.volume, t('common.driveFallback'));
  }
  function volNameById(id: string): string {
    const cv = allVolumes.find((v) => v.volume.id === id);
    return cv ? volName(cv) : t('common.driveFallback');
  }

  function isIndexed(id: string): boolean {
    return locVolumes.includes(id);
  }

  function modeFor(id: string): LocMode {
    return locModes[id] ?? ((locRoots[id]?.length ?? 0) > 0 ? 'folders' : 'whole');
  }
  function setMode(id: string, mode: LocMode) {
    locModes = { ...locModes, [id]: mode };
    if (mode === 'whole') locRoots = { ...locRoots, [id]: [] };
  }
  function setRoots(id: string, roots: string[]) {
    locRoots = { ...locRoots, [id]: roots };
    locModes = { ...locModes, [id]: 'folders' };
  }
  function scopeLabel(id: string): string {
    if (modeFor(id) !== 'folders') return t('settings.locScopeWhole');
    const n = (locRoots[id] ?? []).length;
    return n === 1 ? t('settings.locScopeOne', { n }) : t('settings.locScopeMany', { n });
  }
  /** Roots to save; `missingFolderOn` is set when a drive is in folder mode with nothing ticked. */
  function buildRoots(): { roots: Record<string, string[]>; missingFolderOn: string | null } {
    const roots: Record<string, string[]> = {};
    for (const id of locVolumes) {
      if (modeFor(id) === 'folders') {
        const r = locRoots[id] ?? [];
        if (r.length === 0) return { roots, missingFolderOn: id };
        roots[id] = [...r];
      }
    }
    return { roots, missingFolderOn: null };
  }

  function toggleIndex(id: string, on: boolean) {
    if (on) {
      if (!locVolumes.includes(id)) locVolumes = [...locVolumes, id];
      if (locRoots[id] === undefined) locRoots = { ...locRoots, [id]: [] };
      if (locModes[id] === undefined) locModes = { ...locModes, [id]: 'whole' };
    } else {
      locVolumes = locVolumes.filter((x) => x !== id);
    }
  }

  async function applyAutostart(enabled: boolean) {
    try {
      await backend.set_autostart(enabled);
    } catch (e) {
      toast(t('settings.autostartFailed', { error: errorMessage(e) }), 'warn', 6000);
    }
  }

  /** Save the three location choices, then index the ticked connected drives. */
  async function saveLocations() {
    if (locBusy || indexing.running) return;
    const { roots, missingFolderOn } = buildRoots();
    if (missingFolderOn) {
      const msg = t('settings.locChooseFolderFirst', { name: volNameById(missingFolderOn) });
      locStatus = msg;
      toast(msg, 'warn', 6000);
      return;
    }
    locBusy = true;
    locStatus = null;
    try {
      const payload: Settings = {
        ...form,
        language: getLocale(),
        index_volumes: [...locVolumes],
        index_roots_by_volume: roots,
        destination_volume_id: locDest || null,
        ingest_volume_id: locIngest || null,
      };
      const saved = await backend.save_settings(payload);
      form = {
        ...defaultForm(),
        ...saved,
        inbox_name: normalizeInboxName(saved.inbox_name, saved.language ?? 'en'),
        index_roots: [...(saved.index_roots ?? [])],
        index_volumes: [...(saved.index_volumes ?? [])],
        index_roots_by_volume: cloneRoots(saved.index_roots_by_volume),
        ingest_volume_id: saved.ingest_volume_id ?? null,
      };
      locVolumes = [...saved.index_volumes];
      locRoots = cloneRoots(saved.index_roots_by_volume);
      locModes = { ...locModes, ...modesFrom(locVolumes, locRoots) };
      await applyAutostart(saved.autostart);
      await onChanged();

      // Index the ticked drives that are connected right now, one after another.
      // Status lives in the app-wide indexing store, so it stays visible on the
      // home screen and is still there when Settings is opened again.
      const targets = (overview?.volumes ?? [])
        .filter((v) => locVolumes.includes(v.volume.id) && v.online)
        .map((v) => ({ id: v.volume.id, name: volName(v), scope: scopeLabel(v.volume.id) }));
      locStatus = null;
      const summary = await startIndexing(backend, targets, onChanged);
      toast(scanSummaryText(summary), summary.failed ? 'warn' : 'success', 6000);
    } catch (e) {
      toast(errorMessage(e), 'err');
    } finally {
      locBusy = false;
    }
  }

  // ---- General settings form --------------------------------------------------
  let saving = $state(false);

  async function saveGeneral() {
    if (saving) return;
    const { roots, missingFolderOn } = buildRoots();
    if (missingFolderOn) {
      toast(t('settings.locChooseFolderFirst', { name: volNameById(missingFolderOn) }), 'warn', 6000);
      return;
    }
    saving = true;
    try {
      const saved = await backend.save_settings({
        ...form,
        language: getLocale(),
        index_volumes: [...locVolumes],
        index_roots_by_volume: roots,
        destination_volume_id: locDest || null,
        ingest_volume_id: locIngest || null,
      });
      form = { ...form, ...saved, inbox_name: normalizeInboxName(saved.inbox_name, saved.language), language: saved.language, index_roots_by_volume: cloneRoots(saved.index_roots_by_volume), index_volumes: [...saved.index_volumes], ingest_volume_id: saved.ingest_volume_id ?? null };
      locVolumes = [...saved.index_volumes];
      locRoots = cloneRoots(saved.index_roots_by_volume);
      locModes = { ...locModes, ...modesFrom(locVolumes, locRoots) };
      await applyAutostart(saved.autostart);
      await onChanged();
      toast(t('settings.saved'), 'success');
    } catch (e) {
      toast(errorMessage(e), 'err');
    } finally {
      saving = false;
    }
  }

  // ---- Single drive rescan (maintenance) ------------------------------------------
  let scanningId = $state<string | null>(null);
  async function rescan(volumeId: string, name: string) {
    if (indexing.running) return;
    scanningId = volumeId;
    try {
      const summary = await startIndexing(
        backend,
        [{ id: volumeId, name, scope: t('settings.locScopeWhole') }],
        onChanged,
      );
      toast(
        summary.failed ? scanSummaryText(summary) : t('settings.rescanDone', { name, count: photoCount(summary.total) }),
        summary.failed ? 'warn' : 'success',
      );
    } finally {
      scanningId = null;
    }
  }

  // ---- Questions from users -------------------------------------------------------
  let questions = $state<Question[]>([]);
  let showResolved = $state(false);
  let questionsLoading = $state(false);
  let questionsError = $state<string | null>(null);

  async function loadQuestions() {
    questionsLoading = true;
    questionsError = null;
    try {
      questions = await backend.questions(showResolved);
    } catch (e) {
      questionsError = errorMessage(e);
    } finally {
      questionsLoading = false;
    }
  }

  $effect(() => {
    if (unlocked) void loadQuestions();
  });

  let resolvingQuestionId = $state<number | null>(null);

  async function resolveQuestion(id: number) {
    if (resolvingQuestionId !== null) return;
    resolvingQuestionId = id;
    questionsError = null;
    try {
      await backend.resolve_question(id, null);
      // Optimistic update so the row disappears (or shows "handled") immediately.
      questions = showResolved
        ? questions.map((q) => (q.id === id ? { ...q, resolved_at: new Date().toISOString() } : q))
        : questions.filter((q) => q.id !== id);
      toast(t('settings.questionHandledToast'), 'success', 2500);
      await loadQuestions();
      await onChanged();
    } catch (e) {
      questionsError = t('settings.questionsResolveFailed', { error: errorMessage(e) });
      toast(questionsError, 'err', 6000);
    } finally {
      resolvingQuestionId = null;
    }
  }

  function qTime(iso: string): string {
    const d = new Date(iso);
    if (isNaN(d.getTime())) return '';
    return `${d.toLocaleDateString(localeTag(), { day: 'numeric', month: 'short' })} ${d.toLocaleTimeString(localeTag(), { hour: '2-digit', minute: '2-digit' })}`;
  }
  function contextLabel(c: string | null): string {
    if (!c) return '';
    const map: Record<string, string> = { hulp: t('settings.contextHelp'), fotoviewer: t('settings.contextViewer'), kaart: t('settings.contextCard'), wizard: t('settings.contextCard') };
    return map[c] ?? c;
  }

  // ---- App updates (Tauri updater; GitHub Releases) --------------------------------
  let appVersion = $state('');
  let updateInfo = $state<UpdateInfo | null>(null);
  let updateChecked = $state(false);
  let updateChecking = $state(false);
  let updateInstalling = $state(false);
  let updateError = $state<string | null>(null);

  async function checkForUpdate() {
    if (updateChecking || updateInstalling) return;
    updateChecking = true;
    updateError = null;
    try {
      updateInfo = await backend.check_update();
      updateChecked = true;
    } catch (e) {
      updateError = t('settings.updateError', { error: errorMessage(e) });
    } finally {
      updateChecking = false;
    }
  }

  // Came here from the "new version" notice: look for it right away.
  if (untrack(() => initialTab) === 'updates') onMount(() => void checkForUpdate());

  async function installUpdate() {
    if (updateInstalling) return;
    updateInstalling = true;
    updateError = null;
    try {
      await backend.install_update();
      // On Windows the app exits while the installer runs; elsewhere it restarts after installing.
      toast(t('settings.updateRestarting'), 'info', 8000);
    } catch (e) {
      updateError = t('settings.updateError', { error: errorMessage(e) });
    } finally {
      updateInstalling = false;
    }
  }

  // ---- Local log file (troubleshooting) -------------------------------------------
  let logOpen = $state(false);
  let logText = $state('');
  let logPath = $state<string | null>(null);
  let logError = $state<string | null>(null);

  async function loadLog() {
    if (logOpen) {
      logOpen = false;
      return;
    }
    logError = null;
    try {
      logPath = await backend.log_path();
      logText = await backend.log_tail(200);
      logOpen = true;
    } catch (e) {
      logError = errorMessage(e);
    }
  }

  // ---- PIN change --------------------------------------------------------------
  let curPin = $state('');
  let newPin = $state('');
  let newPin2 = $state('');
  let pinSaveBusy = $state(false);
  let pinSaveError = $state<string | null>(null);

  async function savePin() {
    pinSaveError = null;
    if (!/^\d{4,8}$/.test(newPin)) {
      pinSaveError = t('settings.pinTooShort');
      return;
    }
    if (newPin !== newPin2) {
      pinSaveError = t('settings.pinMismatch');
      return;
    }
    pinSaveBusy = true;
    try {
      await backend.set_pin(pinSet ? curPin : null, newPin);
      pinSet = true;
      curPin = '';
      newPin = '';
      newPin2 = '';
      toast(t('settings.pinSaved'), 'success');
    } catch (e) {
      const code = e && typeof e === 'object' && 'code' in e ? (e as { code: string }).code : '';
      pinSaveError = code === 'wrong_pin' ? t('settings.pinWrongCurrent') : errorMessage(e);
    } finally {
      pinSaveBusy = false;
    }
  }
</script>

<div class="page-head">
  <h1>{t('settings.title')}</h1>
</div>

{#if pinSet === null}
  <div class="empty"><span class="spinner"></span></div>
{:else if !unlocked}
  <div class="card pin-card" style="max-width: 460px; margin: 0 auto">
    <h2>{t('settings.pinGateTitle')}</h2>
    <p class="muted small">{t('settings.pinGateSub')}</p>
    <form onsubmit={(e) => { e.preventDefault(); void submitPin(); }}>
      <label class="field" style="margin-top: 14px">
        <span>{t('settings.pinInputLabel')}</span>
        <input
          bind:this={pinField}
          class="input pin-input"
          type="password"
          inputmode="numeric"
          pattern="[0-9]*"
          maxlength="8"
          autocomplete="off"
          aria-describedby="pin-count"
          value={pinInput}
          oninput={onPinInput}
          disabled={pinBusy}
        />
      </label>
      <p id="pin-count" class="small muted pin-count" aria-live="polite">{t('settings.pinDotsAria', { n: pinInput.length })}</p>
      {#if pinError}<p class="callout err" role="alert" style="margin: 12px 0 0">{pinError}</p>{/if}
      <button type="submit" class="btn btn-primary btn-lg" style="width: 100%; margin-top: 14px" disabled={!pinInput || pinBusy}>
        {#if pinBusy}<span class="spinner" style="border-color: rgba(255,255,255,0.4); border-top-color: #fff"></span>{/if}
        {t('settings.pinUnlock')}
      </button>
    </form>
  </div>
{:else}
  <div class="stack">
    {#if pinSet === false}
      <div class="callout info">{t('settings.noPinBanner')}</div>
    {/if}

    <div class="row wrap settings-tabs" role="tablist" aria-label={t('settings.title')}>
      {#each [
        ['general', t('settings.generalTitle')],
        ['saving', t('settings.savingTab')],
        ['locations', t('settings.locTitle')],
        ['drives', t('settings.rescanTitle')],
        ['help', t('settings.helpTab')],
        ['updates', t('settings.updatesTitle')],
        ['activity', t('settings.activityTab')],
        ['pin', t('settings.pinTitle')],
      ] as [id, label] (id)}
        <button type="button" role="tab" aria-selected={settingsTab === id} class="chip" class:active={settingsTab === id} onclick={() => { settingsTab = id as typeof settingsTab; }}>{label}</button>
      {/each}
    </div>

    <!-- Saving photos: automatic folders for new photos saved to a drive -->
    <section class="card" class:hidden={settingsTab !== 'saving'}>
      <h2>{t('settings.savingTab')}</h2>
      <p class="small muted">{t('settings.savingSub')}</p>
      <div class="stack" style="gap: 10px">
        {#each [
          ['year-monthname-day', t('settings.structDate'), t('settings.structDateExample')],
          ['year-monthname', t('settings.structMonthName'), t('settings.structMonthNameExample')],
          ['custom', t('settings.structCustom'), t('settings.structCustomExample')],
        ] as [id, label, example] (id)}
          <label class="card card-flat" style="display:flex;gap:12px;align-items:flex-start;padding:12px 14px;cursor:pointer;border-color:{(form.folder_structure ?? 'year-monthname-day') === id ? 'var(--primary)' : 'var(--border)'}">
            <input type="radio" name="folder-structure" value={id} checked={(form.folder_structure ?? 'year-monthname-day') === id} onchange={() => (form.folder_structure = id)} />
            <span><strong>{label}</strong>{#if id === 'year-monthname-day'}<span class="badge success" style="margin-left:8px">{t('settings.recommended')}</span>{/if}<br><span class="small muted">{example}</span></span>
          </label>
        {/each}
      </div>
      {#if (form.folder_structure ?? 'year-monthname-day') === 'custom'}
        <div class="card card-flat" style="padding:14px 16px;margin-top:12px">
          <label class="field"><span>{t('settings.folderTemplate')}</span>
            <input class="input" bind:value={form.folder_template} spellcheck="false" placeholder="Foto's/YYYY/MMMM/DD MMMM YYYY" />
          </label>
          <p class="small muted" style="margin:8px 0 0">{t('settings.folderTags')}</p>
        </div>
      {/if}
      <div class="callout info" style="margin-top:14px">{t('settings.savingPreview')} <strong>{(form.folder_structure ?? 'year-monthname-day') === 'custom' ? (form.folder_template || '') : (form.folder_structure ?? 'year-monthname-day') === 'year-monthname' ? "Foto's / 2026 / December" : "Foto's / 2026 / December / 24 December 2026"}</strong></div>
      <p class="small muted">{t('settings.savingNote')}</p>
      <div class="row" style="margin-top:14px">
        <button class="btn btn-primary" disabled={saving} onclick={saveGeneral}>
          {#if saving}<span class="spinner" style="border-color: rgba(255,255,255,0.4); border-top-color: #fff"></span>{/if}
          {t('settings.save')}
        </button>
      </div>
    </section>

    <!-- ======================= LOCATIES (simple setup) ======================= -->
    <section class="card loc-card" class:hidden={settingsTab !== 'locations'} aria-label={t('settings.locAria')}>
      <h2>{t('settings.locTitle')}</h2>
      <p class="small muted" style="margin-top: 0">{t('settings.locSub')}</p>

      <h3 class="loc-title">{t('settings.locStep1')}</h3>
      {#if dataDrives.length === 0}
        <p class="small muted">{t('settings.locNoDrivesPrefix')} <strong>{t('settings.locNoDrivesLink')}</strong> {t('settings.locNoDrivesSuffix')}</p>
      {/if}
      {#each dataDrives as cv (cv.volume.id)}
        <div class="loc-row">
          <label class="row loc-check">
            <input type="checkbox" checked={isIndexed(cv.volume.id)} onchange={(e) => toggleIndex(cv.volume.id, e.currentTarget.checked)} />
            <span>
              <strong>{volName(cv)}</strong>
              <span class="small muted">{#if volumeLabel(cv.volume)} · {volumeLabel(cv.volume)}{/if}{#if cv.volume.last_letter} · {cv.volume.last_letter}:{/if} · {cv.online ? t('settings.locFree', { size: formatGB(cv.volume.free_bytes) }) : t('common.notConnectedLower')}</span>
            </span>
          </label>
          {#if isIndexed(cv.volume.id)}
            {#if !cv.online}
              <p class="small muted loc-hint">{t('settings.locOfflineHint')}</p>
            {:else}
              <div class="loc-hint">
                <div class="row wrap gap-sm" role="group" aria-label={t('settings.locFoldersTreeAria')}>
                  <button
                    type="button"
                    class="chip"
                    class:active={modeFor(cv.volume.id) === 'whole'}
                    aria-pressed={modeFor(cv.volume.id) === 'whole'}
                    onclick={() => setMode(cv.volume.id, 'whole')}
                  >{t('settings.locWhole')}</button>
                  <button
                    type="button"
                    class="chip"
                    class:active={modeFor(cv.volume.id) === 'folders'}
                    aria-pressed={modeFor(cv.volume.id) === 'folders'}
                    onclick={() => setMode(cv.volume.id, 'folders')}
                  >{t('settings.locOnlyFolders')}</button>
                </div>
                {#if modeFor(cv.volume.id) === 'folders'}
                  <FolderTree
                    backend={backend}
                    volumeId={cv.volume.id}
                    roots={locRoots[cv.volume.id] ?? []}
                    onchange={(roots) => setRoots(cv.volume.id, roots)}
                  />
                {:else}
                  <p class="small muted" style="margin: 8px 0 0">{t('settings.locWholeNote')}</p>
                {/if}
              </div>
            {/if}
          {/if}
        </div>
      {/each}

      <h3 class="loc-title">{t('settings.locStep2')}</h3>
      <div class="grid2">
        <label class="field">
          <span>{t('settings.locDestLabel')}</span>
          <select class="select" bind:value={locDest}>
            <option value={null}>{t('settings.locChooseDrive')}</option>
            {#each dataDrives as cv (cv.volume.id)}
              <option value={cv.volume.id}>{volName(cv)}{#if cv.volume.last_letter} ({cv.volume.last_letter}:){/if}{cv.online ? ` · ${t('settings.locFree', { size: formatGB(cv.volume.free_bytes) })}` : ` · ${t('common.notConnectedLower')}`}</option>
            {/each}
          </select>
          <span class="small muted">{t('settings.locDestNotePrefix')} <code>{folderExample(form)}</code> {t('settings.locDestNoteSuffix')}</span>
        </label>
        <label class="field">
          <span>{t('settings.locStep3')}</span>
          <select class="select" bind:value={locIngest}>
            <option value={null}>{t('settings.locAuto')}</option>
            {#each ingestOptions as cv (cv.volume.id)}
              <option value={cv.volume.id}>
                {volName(cv)}{#if cv.volume.last_letter} ({cv.volume.last_letter}:){/if}{cv.looks_like_card ? ` · ${t('settings.locKindCard')}` : ` · ${t('settings.locKindDrive')}`}
              </option>
            {/each}
          </select>
          <span class="small muted">{t('settings.locStep3Note')}</span>
        </label>
      </div>

      <div class="row wrap" style="margin-top: 16px; align-items: center">
        <button class="btn btn-primary btn-lg" disabled={locBusy || indexing.running} onclick={saveLocations}>
          {#if locBusy || indexing.running}<span class="spinner" style="border-color: rgba(255,255,255,0.4); border-top-color: #fff"></span>{/if}
          {locBusy || indexing.running ? t('settings.locBusy') : t('settings.locSave')}
        </button>
        {#if locDest === null && locVolumes.length > 0}<span class="small muted">{t('settings.locChooseDestHint')}</span>{/if}
      </div>
      {#if indexing.items.length > 0}
        <ul class="list-reset scan-list" aria-live="polite">
          {#each indexing.items as s (s.id)}
            <li class="row gap-sm wrap"><strong>{s.name}</strong><span class="small muted">{s.scope}</span><span class="small">{scanStatusText(s)}</span></li>
          {/each}
        </ul>
      {/if}
      {#if indexing.summary && !indexing.running}
        <p class="callout" class:ok={!indexing.summary.failed} class:err={indexing.summary.failed > 0} style="margin-top: 10px">{scanSummaryText(indexing.summary)}</p>
      {/if}
      {#if locStatus}<p class="callout ok" style="margin-top: 10px">{locStatus}</p>{/if}
    </section>

    <!-- Help: helper contact + questions from users -->
    <section class="card" class:hidden={settingsTab !== 'help'}>
      <h2>{t('settings.helpTab')}</h2>
      <p class="small muted">{t('settings.helpSub')}</p>
      <div class="grid2" style="margin-bottom: 14px">
        <label class="field"><span>{t('settings.workerName')}</span>
          <input class="input" bind:value={form.worker_name} placeholder={t('settings.workerNamePlaceholder')} />
        </label>
        <label class="field"><span>{t('settings.workerEmail')}</span>
          <input class="input" type="email" bind:value={form.worker_email} placeholder={t('settings.workerEmailPlaceholder')} />
        </label>
      </div>
      <div class="row between wrap">
        <h3 style="margin: 0">{t('settings.questionsTitle')}</h3>
        <button class="btn btn-secondary btn-sm" onclick={loadQuestions} disabled={questionsLoading}>
          {#if questionsLoading}<span class="spinner"></span>{/if}
          {t('common.refresh')}
        </button>
      </div>
      <p class="small muted" style="margin-top: 6px">{t('settings.questionsSub')}</p>
      <label class="row small gap-sm" style="margin: 4px 0 10px">
        <input type="checkbox" bind:checked={showResolved} onchange={loadQuestions} />
        {t('settings.questionsShowResolved')}
      </label>
      {#if questionsError}<p class="callout err">{questionsError}</p>{/if}
      {#if questions.length === 0 && !questionsLoading}
        <p class="small muted" style="margin: 0">{t('settings.questionsNone')}</p>
      {/if}
      {#each questions as q (q.id)}
        <div class="question-row" class:resolved={!!q.resolved_at}>
          <div class="grow">
            <div class="q-text">{q.text}</div>
            <div class="small muted">{qTime(q.created_at)}{q.context ? ` · ${contextLabel(q.context)}` : ''}{#if q.resolved_at} · {t('settings.questionsHandled')}{/if}</div>
          </div>
          {#if !q.resolved_at}
            <button class="btn btn-secondary btn-sm" disabled={resolvingQuestionId === q.id} onclick={() => resolveQuestion(q.id)}>
              {#if resolvingQuestionId === q.id}<span class="spinner"></span>{/if}
              {t('settings.questionsResolve')}
            </button>
          {/if}
        </div>
      {/each}
      <div class="row" style="margin-top: 14px">
        <button class="btn btn-primary" disabled={saving} onclick={saveGeneral}>
          {#if saving}<span class="spinner" style="border-color: rgba(255,255,255,0.4); border-top-color: #fff"></span>{/if}
          {t('settings.save')}
        </button>
      </div>
    </section>

    <!-- General -->
    <section class="card" class:hidden={settingsTab !== 'general'}>
      <h2>{t('settings.generalTitle')}</h2>
      <div class="grid2">
        <label class="field"><span>{t('settings.language')}</span>
          <select class="select" value={form.language} onchange={(e) => {
            const lang = (e.target as HTMLSelectElement).value;
            const wasDefault = !form.inbox_name.trim() || INBOX_DEFAULTS.includes(form.inbox_name);
            form.language = lang;
            setLocale(lang);
            if (wasDefault) form.inbox_name = inboxDefault(lang);
          }}>
            <option value="en">{t('settings.languageEn')}</option>
            <option value="nl">{t('settings.languageNl')}</option>
          </select>
          <span class="small muted">{t('settings.languageDesc')}</span>
        </label>
        <label class="field"><span>{t('settings.slideshowSeconds')}</span>
          <input class="input" type="number" min="3" max="10" bind:value={form.slideshow_seconds} />
        </label>
        <label class="field"><span>{t('settings.inboxName')}</span>
          <input class="input" bind:value={form.inbox_name} />
        </label>
      </div>
      <div style="margin-top: 12px">
        <label class="switch-row"><span>{t('settings.slideshowLoop')}<div class="desc">{t('settings.slideshowLoopDesc')}</div></span>
          <input class="switch" type="checkbox" bind:checked={form.slideshow_loop} />
        </label>
        <label class="switch-row"><span>{t('settings.filmstrip')}<div class="desc">{t('settings.filmstripDesc')}</div></span>
          <input class="switch" type="checkbox" bind:checked={form.viewer_filmstrip} />
        </label>
        <label class="switch-row"><span>{t('settings.autostart')}<div class="desc">{t('settings.autostartDesc')}</div></span>
          <input class="switch" type="checkbox" bind:checked={form.autostart} />
        </label>
      </div>
      <div class="row" style="margin-top: 14px">
        <button class="btn btn-primary" disabled={saving} onclick={saveGeneral}>
          {#if saving}<span class="spinner" style="border-color: rgba(255,255,255,0.4); border-top-color: #fff"></span>{/if}
          {t('settings.save')}
        </button>
      </div>
    </section>

    <!-- Drives / rescan -->
    <section class="card" class:hidden={settingsTab !== 'drives'}>
      <h2>{t('settings.rescanTitle')}</h2>
      <p class="small muted">{t('settings.rescanSub')}</p>
      <div class="row wrap">
        {#each allVolumes.filter((v) => v.online) as v (v.volume.id)}
          <button class="btn btn-secondary" disabled={scanningId === v.volume.id} onclick={() => rescan(v.volume.id, volName(v))}>
            {#if scanningId === v.volume.id}<span class="spinner"></span>{:else}<Icon name="search" />{/if}
            {volName(v)}
          </button>
        {/each}
      </div>
    </section>

    <!-- PIN -->
    <section class="card" class:hidden={settingsTab !== 'pin'}>
      <h2>{t('settings.pinTitle')}</h2>
      <p class="small muted">{t('settings.pinSub')}</p>
      <div class="grid2">
        {#if pinSet}
          <label class="field"><span>{t('settings.pinCurrent')}</span>
            <input class="input" type="password" inputmode="numeric" maxlength="8" bind:value={curPin} autocomplete="off" />
          </label>
        {/if}
        <label class="field"><span>{t('settings.pinNew')}</span>
          <input class="input" type="password" inputmode="numeric" maxlength="8" bind:value={newPin} autocomplete="off" />
        </label>
        <label class="field"><span>{t('settings.pinNewAgain')}</span>
          <input class="input" type="password" inputmode="numeric" maxlength="8" bind:value={newPin2} autocomplete="off" />
        </label>
      </div>
      {#if pinSaveError}<p class="callout err" style="margin-top: 10px">{pinSaveError}</p>{/if}
      <div class="row" style="margin-top: 12px">
        <button class="btn btn-primary" disabled={pinSaveBusy || !newPin} onclick={savePin}>
          {#if pinSaveBusy}<span class="spinner" style="border-color: rgba(255,255,255,0.4); border-top-color: #fff"></span>{/if}
          {t('settings.pinSave')}
        </button>
      </div>
    </section>

    <!-- App updates -->
    <section class="card" class:hidden={settingsTab !== 'updates'} aria-label={t('settings.updatesTitle')}>
      <div class="row between wrap">
        <h2 style="margin: 0">{t('settings.updatesTitle')}</h2>
        {#if appVersion}<span class="small muted">{t('settings.versionLabel', { version: appVersion })}</span>{/if}
      </div>
      <p class="small muted" style="margin-top: 6px">{t('settings.updatesSub')}</p>
      {#if updateError}<p class="callout err" role="alert">{updateError}</p>{/if}
      {#if updateInfo}
        <div class="callout info" style="margin-bottom: 10px">
          <strong>{t('settings.updateAvailable', { version: updateInfo.version })}</strong>
          {#if updateInfo.notes}<div class="small muted" style="margin-top: 4px">{updateInfo.notes}</div>{/if}
          {#if updateInfo.installable}
            <div class="row wrap" style="margin-top: 8px; align-items: center">
              <button class="btn btn-primary" disabled={updateInstalling} onclick={installUpdate}>
                {#if updateInstalling}<span class="spinner" style="border-color: rgba(255,255,255,0.4); border-top-color: #fff"></span>{/if}
                {updateInstalling ? t('settings.updateInstalling') : t('settings.updateInstall')}
              </button>
              {#if updateInstalling}<span class="small muted">{t('settings.updateRestarting')}</span>{/if}
            </div>
          {:else}
            <p class="small muted" style="margin: 8px 0 0">{t('settings.updateManual')}</p>
          {/if}
        </div>
      {:else if updateChecked}
        <p class="callout ok" style="margin-bottom: 10px">{t('settings.updateUpToDate')}</p>
      {/if}
      <div class="row wrap">
        <button class="btn btn-secondary" disabled={updateChecking || updateInstalling} onclick={checkForUpdate}>
          {#if updateChecking}<span class="spinner"></span>{/if}
          {updateChecking ? t('settings.updateChecking') : t('settings.checkUpdates')}
        </button>
      </div>
    </section>

    <!-- Plain-language history of what Kiekbuddy did (moved from the main menu) -->
    <section class="card" class:hidden={settingsTab !== 'activity'} aria-label={t('history.title')}>
      <History backend={backend} />
    </section>

    <!-- Log file for troubleshooting -->
    <section class="card" class:hidden={settingsTab !== 'activity'}>
      <h2>{t('settings.logTitle')}</h2>
      <p class="small muted">{t('settings.logSub')}</p>
      {#if logError}<p class="callout err">{logError}</p>{/if}
      <div class="row wrap">
        <button class="btn btn-secondary" onclick={loadLog}>{logOpen ? t('settings.logHide') : t('settings.logShow')}</button>
        {#if logPath}<span class="small muted" style="overflow-wrap: anywhere">{logPath}</span>{/if}
      </div>
      {#if logOpen}<pre class="log-box" role="region" tabindex="0" aria-label={t('settings.logAria')}>{logText || t('settings.logEmpty')}</pre>{/if}
    </section>
  </div>
{/if}

<style>
  .settings-tabs { margin-bottom: 4px; }
  .hidden { display: none !important; }
  .grid2 { display: grid; grid-template-columns: 1fr 1fr; gap: 14px 18px; }
  .pin-input { font-size: 22px; letter-spacing: 0.35em; text-align: center; min-height: 54px; }
  .pin-count { text-align: center; margin: 8px 0 0; }
  .question-row { display: flex; gap: 12px; align-items: center; padding: 12px 0; border-bottom: 1px dashed var(--border); }
  .question-row:last-of-type { border-bottom: none; }
  .question-row.resolved { opacity: 0.6; }
  .q-text { font-weight: 600; font-size: 17px; overflow-wrap: anywhere; }
  .log-box { background: #1b2224; color: #e8e6e0; border-radius: 12px; padding: 12px 14px; font: 13px/1.5 ui-monospace, 'Cascadia Mono', monospace; max-height: 280px; overflow: auto; white-space: pre-wrap; word-break: break-word; margin: 12px 0 0; }
  .loc-card { border-color: var(--primary); }
  .loc-title { font-size: 19px; margin: 14px 0 8px; }
  .loc-title:first-of-type { margin-top: 6px; }
  .loc-row { padding: 10px 12px; border: 1px solid var(--border); border-radius: 12px; background: var(--surface-2); margin-bottom: 8px; }
  .loc-check { align-items: center; gap: 10px; cursor: pointer; font-size: 18px; }
  .loc-check input { width: 22px; height: 22px; accent-color: var(--primary); }
  .loc-hint { margin: 8px 0 0 32px; }
  .folder-chip { min-height: 36px; font-size: 15px; padding: 4px 12px; }
  .scan-list { margin: 12px 0 0; display: flex; flex-direction: column; gap: 4px; }
  code { background: #ece8de; padding: 1px 6px; border-radius: 6px; font-size: 14px; }
  @media (max-width: 800px) { .grid2 { grid-template-columns: 1fr; } }
</style>
