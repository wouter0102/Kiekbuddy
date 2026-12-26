<script lang="ts">
  // Deleting photos the user does not want: one question, progress, then the
  // result with Undo. The question says exactly what will happen: to the Trash,
  // or gone for good.
  import { enterDialog, trapTabKey } from '../a11y';
  import type { Backend, DeleteRequest } from '../types';
  import CardThumb from './CardThumb.svelte';
  import PhotoThumb from './PhotoThumb.svelte';
  import { t } from '../i18n.svelte';
  import { errorMessage } from '../state/toasts.svelte';
  import { formatDate, photoCount } from '../format';

  let {
    backend,
    request,
    onClose,
  }: { backend: Backend; request: DeleteRequest; onClose: () => void } = $props();

  const BATCH = 25;
  let phase = $state<'confirm' | 'working' | 'result'>('confirm');
  let done = $state(0);
  let stopping = $state(false);
  let undoing = $state(false);
  let removed = $state<string[]>([]);
  let keptCount = $state(0);
  let putBack = $state<number | null>(null);
  let failure = $state<string | null>(null);

  const items = $derived(request.items);
  const total = $derived(items.length);
  const only = $derived(items.filter((p) => !request.saved.has(p.rel_path)).length);
  const days = $derived.by(() => {
    const counts = new Map<string, number>();
    for (const p of items) {
      const day = (p.taken_local ?? '').slice(0, 10);
      counts.set(day, (counts.get(day) ?? 0) + 1);
    }
    return [...counts].sort(([a], [b]) => b.localeCompare(a));
  });

  async function start() {
    phase = 'working';
    const rels = items.map((p) => p.rel_path);
    try {
      for (let i = 0; i < rels.length && !stopping; i += BATCH) {
        const batch = rels.slice(i, i + BATCH);
        const report = request.remove
          ? await request.remove(batch)
          : await backend.delete_files(request.volumeId, batch, !request.hasBin);
        removed = [...removed, ...report.removed];
        keptCount += report.kept.length;
        done += batch.length;
        request.onRemoved(report.removed);
      }
    } catch (e) {
      failure = errorMessage(e);
    }
    phase = 'result';
  }

  async function undo() {
    undoing = true;
    failure = null;
    try {
      const back = await backend.restore_deleted(request.volumeId, removed);
      putBack = back.length;
      request.onRestored(back);
    } catch (e) {
      failure = errorMessage(e);
    } finally {
      undoing = false;
    }
  }

  function modal(node: HTMLElement) {
    const restore = enterDialog(node);
    node.querySelector<HTMLElement>('[data-safe]')?.focus();
    const onKey = (e: KeyboardEvent) => {
      e.stopPropagation();
      if (e.key === 'Tab') trapTabKey(e, node);
      else if (e.key === 'Escape' && phase === 'confirm') {
        e.preventDefault();
        onClose();
      }
    };
    node.addEventListener('keydown', onKey);
    return {
      destroy() {
        node.removeEventListener('keydown', onKey);
        restore();
      },
    };
  }
</script>

{#if phase === 'confirm'}
  <div class="delete-back">
    <div class="delete-box" class:forever={!request.hasBin} use:modal tabindex="-1" role="alertdialog" aria-modal="true" aria-labelledby="delete-title">
      <h2 id="delete-title">
        {request.hasBin ? t('delete.askBin', { count: photoCount(total) }) : t('delete.askForever', { count: photoCount(total) })}
      </h2>
      {#if request.hasBin}
        <p>{t('delete.binNote')}</p>
      {:else}
        <p class="callout err"><strong>{t('delete.noBin')}</strong> {t('delete.noBinNote')}</p>
      {/if}
      {#if total > 8}
        <ul>
          {#each days.slice(0, 5) as [day, count] (day)}
            <li>{day ? formatDate(day) : t('common.unknownDate')}: <strong>{photoCount(count)}</strong></li>
          {/each}
          {#if days.length > 5}<li>{t('delete.moreDays', { n: days.length - 5 })}</li>{/if}
        </ul>
      {/if}
      <div class="delete-photos" class:one={total === 1}>
        {#each items.slice(0, 8) as p (p.rel_path)}
          <div class="delete-photo">
            {#if p.photo_id != null}
              <PhotoThumb {backend} photoId={p.photo_id} tier={total === 1 ? 'preview' : 'thumb'} alt={p.filename} ext={p.ext} />
            {:else}
              <CardThumb {backend} volumeId={request.volumeId} relPath={p.rel_path} alt={p.filename} />
            {/if}
            <span class="small muted">{p.filename}</span>
          </div>
        {/each}
      </div>
      {#if total > 8}
        <p class="small muted">
          {t('delete.more', { n: total - 8 })}
          {#if request.onReview}<button type="button" class="back-link" onclick={() => { request.onReview?.(); onClose(); }}>{t('delete.lookAll')}</button>{/if}
        </p>
      {/if}
      {#if request.keptNote}
        <p class="small">{request.keptNote}</p>
      {:else if only > 0}
        <p class="callout warn"><strong>{total === 1 ? t('delete.onlyOne') : t('delete.onlyMany', { n: only, total })}</strong></p>
      {/if}
      {#if !request.keptNote && total - only > 0}
        <p class="small">{total === 1 ? t('delete.copyStaysOne') : t('delete.copiesStay', { n: total - only })}</p>
      {/if}
      <div class="row wrap" style="margin-top: 20px">
        <button type="button" class="btn btn-primary btn-lg" data-safe onclick={onClose}>{t('delete.keep')}</button>
        <span class="grow"></span>
        <button type="button" class="btn btn-danger btn-lg" onclick={start}>{request.hasBin ? t('delete.toBin') : t('delete.forever')}</button>
      </div>
    </div>
  </div>
{:else if phase === 'working'}
  <div class="delete-back">
    <div class="delete-box" use:modal tabindex="-1" role="alertdialog" aria-modal="true" aria-label={t('delete.working')}>
      <h2>{t('delete.working')}</h2>
      <p aria-live="polite"><strong>{t('delete.progress', { done, total })}</strong> {t('cleanup.keepConnected')}</p>
      <div class="progress" role="progressbar" aria-valuemin="0" aria-valuemax={total} aria-valuenow={done}><span style={`width: ${Math.round((done / total) * 100)}%`}></span></div>
      <button type="button" class="btn btn-secondary btn-lg" style="margin-top: 20px" disabled={stopping} onclick={() => (stopping = true)}>{t('common.stop')}</button>
    </div>
  </div>
{:else}
  <div class="undo-bar" role="status">
    <div class="grow">
      {#if putBack != null}
        <div>{t('delete.putBack', { count: photoCount(putBack) })}</div>
        {#if putBack < removed.length}<div class="small">{t('delete.notPutBack', { n: removed.length - putBack })}</div>{/if}
      {:else}
        <div>
          {removed.length === 0 ? t('delete.nothing') : request.hasBin ? t('delete.movedToBin', { count: photoCount(removed.length) }) : t('delete.deleted', { count: photoCount(removed.length) })}
        </div>
        {#if total - done > 0}<div class="small">{t('delete.notTouched', { n: total - done })}</div>{/if}
        {#if keptCount > 0}<div class="small">{t('delete.couldNot', { n: keptCount })}</div>{/if}
      {/if}
      {#if failure}<div class="small" style="color: var(--danger)">{failure}</div>{/if}
    </div>
    {#if request.hasBin && removed.length > 0 && putBack == null}
      <button type="button" class="btn btn-secondary" disabled={undoing} onclick={undo}>{t('delete.undo')}</button>
    {/if}
    <button type="button" class="btn btn-ghost" disabled={undoing} onclick={onClose}>{t('common.close')}</button>
  </div>
{/if}

<style>
  .delete-back { position: fixed; inset: 0; z-index: 200; background: rgba(19, 23, 26, 0.8); display: grid; place-items: center; padding: 24px; }
  .delete-box { width: min(640px, 100%); max-height: 92vh; overflow: auto; background: var(--surface); color: var(--ink); border-radius: 22px; padding: 28px 32px; }
  .delete-box.forever { border: 4px solid var(--danger); }
  .delete-photos { display: grid; grid-template-columns: repeat(4, 1fr); gap: 10px; margin: 14px 0; }
  .delete-photos.one { grid-template-columns: 1fr; }
  .delete-photo { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .delete-photo :global(.thumb) { width: 100%; aspect-ratio: 4 / 3; border-radius: 12px; }
  .delete-photo span { line-height: 1.6; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .undo-bar { position: fixed; left: 50%; transform: translateX(-50%); bottom: 90px; z-index: 190; width: min(640px, calc(100% - 32px)); display: flex; align-items: center; gap: 12px; background: var(--surface); color: var(--ink); border: 1.5px solid var(--border-strong); border-radius: 16px; box-shadow: var(--shadow); padding: 14px 18px; font-weight: 700; }
</style>
