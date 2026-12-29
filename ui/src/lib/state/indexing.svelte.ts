import type { Backend } from '../types';
import { t } from '../i18n.svelte';
import { photoCount } from '../format';
import { errorMessage } from './toasts.svelte';

export type ScanStatus = 'waiting' | 'counting' | 'counted' | 'failed';

export interface ScanTarget {
  id: string;
  name: string;
  scope: string;
}

export interface ScanItem extends ScanTarget {
  status: ScanStatus;
  seen: number;
  count: number;
  error: string;
}

export interface ScanSummary {
  total: number;
  scanned: number;
  failed: number;
  /** Something was added, changed or gone. */
  changed?: boolean;
  /** Photos that appeared or disappeared, per drive. */
  news?: { name: string; added: number; gone: number }[];
}

/** App-wide indexing status so progress survives route changes (home ↔ settings). */
export const indexing = $state<{
  items: ScanItem[];
  running: boolean;
  summary: ScanSummary | null;
  dismissed: boolean;
  /** A quick look for changes: only shown when it takes a while. */
  quiet: boolean;
}>({ items: [], running: false, summary: null, dismissed: false, quiet: false });

export function updateScanProgress(volumeId: string, photosSeen: number): void {
  const idx = indexing.items.findIndex((x) => x.id === volumeId);
  if (idx < 0) return;
  const item = indexing.items[idx];
  if (item.status !== 'counting') return;
  indexing.items[idx] = { ...item, seen: photosSeen };
}

export function scanStatusText(item: ScanItem): string {
  switch (item.status) {
    case 'waiting':
      return t('settings.locStateWaiting');
    case 'counting':
      return item.seen > 0
        ? t('settings.locStateProgress', { count: photoCount(item.seen) })
        : t('settings.locStateCounting');
    case 'counted':
      return t('settings.locStateCounted', { count: photoCount(item.count) });
    case 'failed':
      return t('settings.locStateFailed', { error: item.error });
  }
}

export function scanSummaryText(summary: ScanSummary): string {
  const countLabel = photoCount(summary.total);
  const base =
    summary.scanned === 1
      ? t('settings.locDoneOne', { count: countLabel })
      : t('settings.locDoneMany', { count: countLabel, n: summary.scanned });
  return base + (summary.failed ? t('settings.locFailedSuffix', { n: summary.failed }) : '');
}

export function activeScanText(): string {
  const active = indexing.items.find((x) => x.status === 'counting');
  if (active) return `${active.name}: ${scanStatusText(active)}`;
  if (indexing.items.some((x) => x.status === 'waiting')) return t('settings.locStateWaiting');
  return '';
}

export async function startIndexing(
  backend: Backend,
  targets: ScanTarget[],
  onFinished?: () => Promise<void> | void,
  quiet = false,
): Promise<ScanSummary> {
  if (indexing.running) {
    return indexing.summary ?? { total: 0, scanned: 0, failed: 0 };
  }
  indexing.dismissed = false;
  indexing.summary = null;
  indexing.running = true;
  indexing.quiet = quiet;
  const longer = setTimeout(() => (indexing.quiet = false), 5000);
  indexing.items = targets.map((t) => ({ ...t, status: 'waiting', seen: 0, count: 0, error: '' }));
  let total = 0;
  let scanned = 0;
  let failed = 0;
  let changed = false;
  const news: ScanSummary['news'] = [];
  for (let i = 0; i < indexing.items.length; i++) {
    const base = indexing.items[i];
    indexing.items[i] = { ...base, status: 'counting', seen: 0, count: 0, error: '' };
    try {
      const stats = await backend.scan_volume(base.id);
      indexing.items[i] = { ...base, status: 'counted', seen: 0, count: stats.photos_seen, error: '' };
      total += stats.photos_seen;
      if (stats.photos_new > 0 || stats.missing_marked > 0) {
        news.push({ name: base.name, added: stats.photos_new, gone: stats.missing_marked });
      }
      changed ||= stats.photos_seen > stats.photos_unchanged || stats.missing_marked > 0;
      scanned++;
    } catch (e) {
      indexing.items[i] = { ...base, status: 'failed', seen: 0, count: 0, error: errorMessage(e) };
      failed++;
    }
  }
  clearTimeout(longer);
  indexing.summary = { total, scanned, failed, changed, news };
  indexing.running = false;
  try {
    await onFinished?.();
  } catch {
    /* refreshing the overview is best effort */
  }
  return indexing.summary;
}

export function dismissIndexing(): void {
  if (indexing.running) return;
  indexing.dismissed = true;
  indexing.items = [];
  indexing.summary = null;
}
