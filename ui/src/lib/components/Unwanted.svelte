<script lang="ts">
  import Icon from './Icon.svelte';
  // Choosing photos to delete because the user does not want them: one photo, a
  // whole day, or everything shown. Built for thousands of photos.
  import { onMount } from 'svelte';
  import type { Backend, CleanupPhoto, DeleteRequest } from '../types';
  import CardThumb from './CardThumb.svelte';
  import PhotoThumb from './PhotoThumb.svelte';
  import PhotoPreview from './PhotoPreview.svelte';
  import { t } from '../i18n.svelte';
  import { errorMessage } from '../state/toasts.svelte';
  import { formatDate, photoCount } from '../format';

  let {
    backend,
    volumeId,
    onBack,
    onDelete,
    onChanged,
    mode = 'delete',
    onReview,
  }: {
    backend: Backend;
    volumeId: string;
    onBack: () => void;
    onDelete: (request: DeleteRequest) => void;
    onChanged: () => void;
    /** `saved`: choose photos to remove that are also saved elsewhere. */
    mode?: 'delete' | 'saved';
    onReview?: (chosen: CleanupPhoto[], total: number) => void;
  } = $props();

  let search = $state('');

  const DAYS_PER_PAGE = 20;
  const FIRST = 8;
  const STEP = 96;
  const VIDEOS = ['mp4', 'mov', 'm4v', 'webm', 'avi', 'mkv'];

  let photos = $state<CleanupPhoto[]>([]);
  let saved = $state<Set<string>>(new Set());
  let hasBin = $state(false);
  let loading = $state(true);
  let failure = $state<string | null>(null);
  let picked = $state<Set<string>>(new Set());
  let gone = $state<Set<string>>(new Set());
  let show = $state<'all' | 'unsaved' | 'saved' | 'chosen'>('all');
  let dayPages = $state(1);
  let groupBy = $state<'day' | 'folder'>('day');
  let perDay = $state<Record<string, number>>({});
  let preview = $state<CleanupPhoto | null>(null);

  const present = $derived(photos.filter((p) => !gone.has(p.rel_path)));
  const shown = $derived.by(() => {
    const q = search.trim().toLowerCase();
    return present.filter(
      (p) =>
        (!q || p.filename.toLowerCase().includes(q) || p.rel_path.toLowerCase().includes(q)) &&
        (show === 'all' ? true : show === 'chosen' ? picked.has(p.rel_path) : saved.has(p.rel_path) === (show === 'saved')),
    );
  });
  const keyOf = (p: CleanupPhoto) =>
    groupBy === 'day' ? (p.taken_local ?? '').slice(0, 10) : p.rel_path.split('/').slice(0, -1).join('/');
  const label = (key: string) =>
    groupBy === 'day'
      ? key ? formatDate(key) : t('common.unknownDate')
      : key ? key.split('/').join(' › ') : t('unwanted.topFolder');
  const groups = $derived.by(() => {
    const map = new Map<string, CleanupPhoto[]>();
    for (const p of shown) {
      const key = keyOf(p);
      const list = map.get(key);
      if (list) list.push(p);
      else map.set(key, [p]);
    }
    return [...map].sort(([a], [b]) => (groupBy === 'day' ? b.localeCompare(a) : a.localeCompare(b)));
  });
  const chosen = $derived(present.filter((p) => picked.has(p.rel_path)));
  const onlyCount = $derived(chosen.filter((p) => !saved.has(p.rel_path)).length);
  const allOn = $derived(shown.length > 0 && shown.every((p) => picked.has(p.rel_path)));

  async function load() {
    loading = true;
    failure = null;
    try {
      const [list, overview] = await Promise.all([backend.cleanup_scan(volumeId), backend.delete_overview(volumeId)]);
      photos = list;
      saved = new Set(overview.saved);
      hasBin = overview.has_bin;
    } catch (e) {
      failure = errorMessage(e);
    } finally {
      loading = false;
    }
  }
  onMount(() => void load());

  function toggle(rel: string) {
    const next = new Set(picked);
    if (next.has(rel)) next.delete(rel);
    else next.add(rel);
    picked = next;
  }
  function toggleMany(list: CleanupPhoto[]) {
    const on = list.every((p) => picked.has(p.rel_path));
    const next = new Set(picked);
    for (const p of list) {
      if (on) next.delete(p.rel_path);
      else next.add(p.rel_path);
    }
    picked = next;
  }

  async function ask() {
    try {
      // Look again: a drive may have been connected or removed meanwhile.
      const overview = await backend.delete_overview(volumeId);
      saved = new Set(overview.saved);
      hasBin = overview.has_bin;
    } catch (e) {
      failure = errorMessage(e);
      return;
    }
    onDelete({
      volumeId,
      items: chosen,
      hasBin,
      saved,
      onReview: () => { show = 'chosen'; dayPages = 1; window.scrollTo({ top: 0 }); },
      onRemoved: (rels) => {
        gone = new Set([...gone, ...rels]);
        const removed = new Set(rels);
        picked = new Set([...picked].filter((r) => !removed.has(r)));
        onChanged();
      },
      onRestored: (rels) => {
        const next = new Set(gone);
        for (const r of rels) next.delete(r);
        gone = next;
        onChanged();
      },
    });
  }
</script>

<button type="button" class="back-link" onclick={onBack}><Icon name="back" /> {t('cleanup.back')}</button>
<h1>{mode === 'saved' ? t('cleanup.selectTitle') : t('unwanted.title')}</h1>
<p class="muted">{mode === 'saved' ? t('cleanup.selectSubCard') : t('unwanted.sub')}</p>

{#if failure}<div class="callout err" style="margin-bottom: 14px">{failure}</div>{/if}
{#if loading}
  <div class="empty"><span class="spinner"></span></div>
{:else if failure && photos.length === 0}
  <div class="empty"><button type="button" class="btn btn-primary" onclick={load}>{t('common.retry')}</button></div>
{:else}
  {#if mode === 'delete'}
  <div class="callout {hasBin ? 'info' : 'warn'}" style="margin-bottom: 14px">
    {#if hasBin}{t('unwanted.binNote')}{:else}<strong>{t('delete.noBin')}</strong> {t('unwanted.noBinNote')}{/if}
  </div>
  {/if}
  <input class="input" type="search" style="margin-bottom: 10px; max-width: 420px" placeholder={t('cleanup.searchPlaceholder')} aria-label={t('cleanup.searchLabel')} bind:value={search} oninput={() => (dayPages = 1)} />
  <div class="row wrap">
    {#each [['all', t('cleanup.showAll')], ['unsaved', t('unwanted.unsaved')], ['saved', t('unwanted.saved')], ['chosen', t('unwanted.chosen')]] as [key, label] (key)}
      <button type="button" class="chip" class:active={show === key} aria-pressed={show === key} onclick={() => { show = key as typeof show; dayPages = 1; }}>{label}</button>
    {/each}
    <span class="grow"></span>
    <button type="button" class="btn btn-secondary" disabled={shown.length === 0} onclick={() => toggleMany(shown)}>
      {allOn ? t('unwanted.unchooseShown', { n: shown.length }) : t('unwanted.chooseShown', { n: shown.length })}
    </button>
  </div>

  <div class="row wrap" style="margin-top: 10px">
    <span class="small muted">{t('unwanted.groupBy')}</span>
    {#each [['day', t('unwanted.byDay')], ['folder', t('unwanted.byFolder')]] as [key, name] (key)}
      <button type="button" class="chip" class:active={groupBy === key} aria-pressed={groupBy === key} onclick={() => { groupBy = key as typeof groupBy; dayPages = 1; }}>{name}</button>
    {/each}
  </div>

  {#if shown.length === 0}
    <div class="empty"><h3>{t('cleanup.emptyFilter')}</h3></div>
  {/if}
  {#each groups.slice(0, dayPages * DAYS_PER_PAGE) as [key, list] (`${groupBy}:${key}`)}
    {@const limit = perDay[`${groupBy}:${key}`] ?? FIRST}
    <section>
      <div class="row between wrap" style="margin: 20px 0 10px">
        <h2 style="margin: 0; font-size: 21px; overflow-wrap: anywhere">{label(key)} <span class="small muted">{photoCount(list.length)}</span></h2>
        <button type="button" class="btn btn-secondary btn-sm" onclick={() => toggleMany(list)}>
          {list.every((p) => picked.has(p.rel_path))
            ? groupBy === 'day' ? t('unwanted.unchooseDay') : t('unwanted.unchooseFolder')
            : groupBy === 'day' ? t('unwanted.chooseDay') : t('unwanted.chooseFolder')}
        </button>
      </div>
      <div class="unwanted-grid">
        {#each list.slice(0, limit) as p (p.rel_path)}
          {@const on = picked.has(p.rel_path)}
          <div class="ut" class:on>
            <button type="button" class="ut-pick" aria-pressed={on} aria-label="{p.filename}{on ? ` — ${t('unwanted.chosen')}` : ''}" onclick={() => toggle(p.rel_path)}>
              <span class="img">
                {#if p.photo_id != null}<PhotoThumb {backend} photoId={p.photo_id} tier="thumb" alt="" ext={p.ext} />
                {:else}<CardThumb {backend} {volumeId} relPath={p.rel_path} alt="" video={VIDEOS.includes(p.ext.toLowerCase())} />{/if}
              </span>
              <span class="check" aria-hidden="true"><Icon name="check" /></span>
              <span class="tag">{on ? t('unwanted.chosen') : saved.has(p.rel_path) ? t('unwanted.saved') : t('unwanted.unsaved')}</span>
            </button>
            <button type="button" class="zoom" onclick={() => (preview = p)} aria-label="{t('cleanup.previewAria')} {p.filename}" title={t('cleanup.previewAria')}><Icon name="zoom" /></button>
          </div>
        {/each}
      </div>
      {#if list.length > limit}
        <button type="button" class="back-link" onclick={() => (perDay = { ...perDay, [`${groupBy}:${key}`]: limit + STEP })}>{t('unwanted.showMore', { n: list.length - limit })}</button>
      {:else if limit > FIRST && list.length > FIRST}
        <button type="button" class="back-link" onclick={() => (perDay = { ...perDay, [`${groupBy}:${key}`]: FIRST })}>{t('unwanted.showFewer')}</button>
      {/if}
    </section>
  {/each}
  {#if groups.length > dayPages * DAYS_PER_PAGE}
    <div class="center" style="margin-top: 18px"><button type="button" class="btn btn-secondary" onclick={() => dayPages++}>{groupBy === 'day' ? t('unwanted.moreDays') : t('unwanted.moreFolders')}</button></div>
  {/if}

  <div class="footer">
    <span><strong>{t('unwanted.count', { n: chosen.length })}</strong>{#if onlyCount > 0}{' · '}{t('unwanted.onlyCount', { n: onlyCount })}{/if}</span>
    <span class="grow"></span>
    {#if chosen.length > 0}<button type="button" class="btn btn-ghost" onclick={() => (picked = new Set())}>{t('unwanted.chooseNone')}</button>{/if}
    {#if mode === 'saved'}
      <button type="button" class="btn btn-primary" disabled={chosen.length === 0} onclick={() => onReview?.(chosen, present.length)}>{t('cleanup.reviewBtn', { n: chosen.length })}</button>
    {:else}
      <button type="button" class="btn btn-danger" disabled={chosen.length === 0} onclick={ask}>{hasBin ? t('delete.toBin') : t('delete.foreverAsk')}</button>
    {/if}
  </div>
{/if}

{#if preview}
  {@const p = preview}
  <PhotoPreview {backend} {volumeId} photo={p} chosen={picked.has(p.rel_path)} chooseLabel={mode === 'saved' ? t('cleanup.previewSelect') : t('unwanted.choose')} unchooseLabel={mode === 'saved' ? t('cleanup.previewUnselect') : t('unwanted.unchoose')} onToggle={() => toggle(p.rel_path)} onClose={() => (preview = null)} />
{/if}

<style>
  .unwanted-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); gap: 12px; }
  .ut { position: relative; border: 2px solid var(--border); border-radius: 14px; overflow: hidden; background: var(--surface); content-visibility: auto; contain-intrinsic-size: auto 150px; }
  .ut.on { border: 3px solid var(--danger); }
  .ut-pick { display: block; width: 100%; padding: 0; border: 0; background: none; cursor: pointer; }
  .img { display: block; aspect-ratio: 1; overflow: hidden; }
  .img :global(.thumb) { width: 100%; height: 100%; }
  .check { position: absolute; left: 8px; top: 8px; width: 28px; height: 28px; border-radius: 8px; border: 2px solid #fff; background: rgba(255, 255, 255, 0.9); color: transparent; display: grid; place-items: center; font-weight: 800; }
  .ut.on .check { background: var(--danger); border-color: var(--danger); color: #fff; }
  .tag { position: absolute; left: 8px; bottom: 8px; border-radius: 999px; padding: 3px 9px; font-size: 12px; font-weight: 800; background: rgba(19, 23, 26, 0.75); color: #fff; }
  .ut.on .tag { background: var(--danger); }
  .zoom { position: absolute; right: 8px; top: 8px; width: 34px; height: 34px; border-radius: 50%; border: 1px solid var(--border); background: rgba(255, 255, 255, 0.94); cursor: pointer; }
  .footer { position: sticky; bottom: 72px; z-index: 5; display: flex; flex-wrap: wrap; align-items: center; gap: 12px; margin-top: 24px; padding: 14px 20px; background: var(--surface); border: 1px solid var(--border); border-radius: 18px; box-shadow: var(--shadow); }
</style>
