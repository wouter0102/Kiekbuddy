<script lang="ts">
  import Icon, { type IconName } from './Icon.svelte';
  import { onMount } from 'svelte';
  import type { Backend, EventItem } from '../types';
  import { toast, errorMessage } from '../state/toasts.svelte';
  import { t, localeTag } from '../i18n.svelte';
  import { photoCount } from '../format';

  let { backend }: { backend: Backend } = $props();

  let events = $state<EventItem[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);

  async function load() {
    loading = true;
    error = null;
    try {
      events = await backend.events(60);
    } catch (e) {
      error = errorMessage(e);
    } finally {
      loading = false;
    }
  }

  onMount(load);

  function parse(payload: string): Record<string, unknown> {
    try {
      return JSON.parse(payload) as Record<string, unknown>;
    } catch {
      return {};
    }
  }

  function count(n: number): string {
    return photoCount(n);
  }

  function describe(ev: EventItem): { icon: IconName; text: string } | null {
    const p = parse(ev.payload_json);
    switch (ev.event_type) {
      case 'ingest_done': {
        const copied = Number(p.copied ?? 0);
        const skipped = Number(p.skipped ?? 0);
        const failed = Number(p.failed ?? 0);
        let text = t('history.ingestCopied', { count: count(copied) });
        if (skipped > 0) text += t('history.skipped', { n: skipped });
        if (failed > 0) text += t('history.failed', { n: failed });
        return { icon: 'saved', text: text + '.' };
      }
      case 'undo_done': {
        const removed = Number(p.removed ?? 0);
        return { icon: 'undo', text: t('history.undoDone', { count: count(removed) }) };
      }
      case 'index_done': {
        const n = Number(p.photos ?? 0);
        return { icon: 'search', text: t('history.indexDone', { count: count(n) }) };
      }
      case 'ejected':
        return { icon: 'eject', text: t('history.ejected') };
      case 'plan_approved':
        return { icon: 'plan', text: t('history.planApproved') };
      case 'album_created':
        return { icon: 'folder', text: t('history.mapCreated', { name: typeof p.name === 'string' ? `: ‘${p.name}’` : '' }) };
      case 'question_asked':
        return { icon: 'question', text: t('history.questionAsked') };
      case 'question_resolved':
        return { icon: 'done', text: t('history.questionResolved') };
      case 'pin_changed':
        return { icon: 'lock', text: t('history.pinChanged') };
      case 'settings_saved':
        return null;
      default:
        return { icon: 'done', text: ev.event_type.replace(/_/g, ' ') };
    }
  }

  function timeOf(iso: string): string {
    const d = new Date(iso);
    if (isNaN(d.getTime())) return '';
    return d.toLocaleTimeString(localeTag(), { hour: '2-digit', minute: '2-digit' });
  }

  function dayOf(iso: string): string {
    const d = new Date(iso);
    if (isNaN(d.getTime())) return '';
    return d.toLocaleDateString(localeTag(), { weekday: 'long', day: 'numeric', month: 'long' });
  }

  let rows = $derived(
    events
      .map((e) => ({ ev: e, desc: describe(e) }))
      .filter((r): r is { ev: EventItem; desc: { icon: IconName; text: string } } => r.desc !== null)
  );

  let grouped = $derived.by(() => {
    const map = new Map<string, { ev: EventItem; desc: { icon: IconName; text: string } }[]>();
    for (const r of rows) {
      const day = dayOf(r.ev.created_at) || t('history.unknownDay');
      const list = map.get(day) ?? [];
      list.push(r);
      map.set(day, list);
    }
    return [...map.entries()];
  });
  void toast;
</script>

<div class="row between wrap">
  <h2 style="margin: 0">{t('history.title')}</h2>
  <button class="btn btn-secondary btn-sm" onclick={load} disabled={loading}>
    {#if loading}<span class="spinner"></span>{/if}
    {t('common.refresh')}
  </button>
</div>

{#if error}
  <div class="callout err">{error}</div>
{:else if loading && rows.length === 0}
  <div class="empty"><span class="spinner"></span><p style="margin-top: 12px">{t('common.loading')}</p></div>
{:else if rows.length === 0}
  <div class="empty" style="padding: 20px 16px">
    <h3>{t('history.empty')}</h3>
  </div>
{:else}
  {#each grouped as [day, list] (day)}
    <section class="history-day" aria-label={day}>
      <h3 style="text-transform: capitalize">{day}</h3>
      <ul class="list-reset">
        {#each list as r (r.ev.id)}
          <li class="event-row">
            <span class="event-icon" aria-hidden="true"><Icon name={r.desc.icon} /></span>
            <span class="grow">{r.desc.text}</span>
            <span class="small muted time">{timeOf(r.ev.created_at)}</span>
          </li>
        {/each}
      </ul>
    </section>
  {/each}
{/if}

<style>
  .history-day { margin-top: 16px; }
  .history-day h3 { margin: 0 0 4px; font-size: 17px; color: var(--muted); }
  .event-row { display: flex; align-items: center; gap: 14px; padding: 12px 0; border-bottom: 1px dashed var(--border); font-size: 17px; }
  .event-row:last-child { border-bottom: none; }
  .event-icon { width: 38px; height: 38px; border-radius: 10px; background: var(--primary-soft); display: grid; place-items: center; font-size: 19px; flex: 0 0 38px; }
  .time { white-space: nowrap; font-variant-numeric: tabular-nums; }
</style>
