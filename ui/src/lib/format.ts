import type { ConnectedVolume, Settings } from './types';
// Formatting helpers shared by the UI. Dates, numbers and coordinates follow
// the current UI language (see i18n.svelte.ts).

import { getLocale } from './i18n.svelte';

const MONTHS: Record<'nl' | 'en', string[]> = {
  nl: [
    'januari', 'februari', 'maart', 'april', 'mei', 'juni',
    'juli', 'augustus', 'september', 'oktober', 'november', 'december',
  ],
  en: [
    'January', 'February', 'March', 'April', 'May', 'June',
    'July', 'August', 'September', 'October', 'November', 'December',
  ],
};

function months(): string[] {
  return MONTHS[getLocale()];
}

/** "14 juli 2026" (nl) / "14 July 2026" (en) from "2024-07-14T10:22:31" */
export function formatDate(iso: string | null | undefined): string {
  if (!iso) return '';
  const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(iso);
  if (!m) return iso;
  const month = months()[Number(m[2]) - 1] ?? m[2];
  return `${Number(m[3])} ${month} ${m[1]}`;
}

/** "14 juli 2026 om 10:22" / "14 July 2026 at 10:22" */
export function formatDateTime(iso: string | null | undefined): string {
  if (!iso) return '';
  const t = /T(\d{2}):(\d{2})/.exec(iso);
  const glue = getLocale() === 'en' ? 'at' : 'om';
  return t ? `${formatDate(iso)} ${glue} ${t[1]}:${t[2]}` : formatDate(iso);
}

/** "juli 2026" / "July 2026" */
export function formatMonth(year: number, month: number): string {
  return `${months()[month - 1] ?? month} ${year}`;
}

const MONTHS_SHORT: Record<'nl' | 'en', string[]> = {
  nl: ['jan', 'feb', 'mrt', 'apr', 'mei', 'jun', 'jul', 'aug', 'sep', 'okt', 'nov', 'dec'],
  en: ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'],
};

/** Short month label for the date picker: "jul" (nl) / "Jul" (en). */
export function formatMonthShort(month: number): string {
  return MONTHS_SHORT[getLocale()][month - 1] ?? String(month);
}

/** Short date for captions: "14 jul 2026" / "14 Jul 2026" */
export function formatDateShort(iso: string | null | undefined): string {
  if (!iso) return '';
  const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(iso);
  if (!m) return iso;
  const month = (months()[Number(m[2]) - 1] ?? '').slice(0, 3);
  return `${Number(m[3])} ${month} ${m[1]}`;
}

function decimalSeparator(): string {
  return getLocale() === 'en' ? '.' : ',';
}

/** 1536 → "1,5 kB" (nl) / "1.5 kB" (en), binary-ish thresholds for photos. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ['kB', 'MB', 'GB', 'TB'];
  let v = bytes / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  const rounded = v >= 100 ? Math.round(v).toString() : v.toFixed(1).replace('.', decimalSeparator());
  return `${rounded.replace(`${decimalSeparator()}0`, '')} ${units[i]}`;
}

/** 1024^3 → "100 GB" */
export function formatGB(bytes: number): string {
  const gb = bytes / 1024 ** 3;
  const sep = decimalSeparator();
  if (gb >= 1000) return `${(gb / 1024).toFixed(1).replace('.', sep).replace(`${sep}0`, '')} TB`;
  const s = gb >= 100 ? Math.round(gb).toString() : gb.toFixed(1).replace('.', sep).replace(`${sep}0`, '');
  return `${s} GB`;
}

/** Coordinates: "48,8584° N, 2,2945° O" (nl) / "48.8584° N, 2.2945° E" (en). */
export function formatCoords(lat: number, lon: number): string {
  const en = getLocale() === 'en';
  const ns = lat >= 0 ? 'N' : en ? 'S' : 'Z';
  const ew = lon >= 0 ? (en ? 'E' : 'O') : 'W';
  const f = (v: number) => Math.abs(v).toFixed(4).replace('.', decimalSeparator());
  return `${f(lat)}° ${ns}, ${f(lon)}° ${ew}`;
}

export function osmUrl(lat: number, lon: number): string {
  return `https://www.openstreetmap.org/?mlat=${lat.toFixed(6)}&mlon=${lon.toFixed(6)}#map=15/${lat.toFixed(6)}/${lon.toFixed(6)}`;
}

export function bingMapsUrl(lat: number, lon: number): string {
  return `bingmaps:?cp=${lat.toFixed(6)}~${lon.toFixed(6)}&lvl=15`;
}

export function hasGps(p: { gps_lat: number | null; gps_lon: number | null }): boolean {
  return typeof p.gps_lat === 'number' && typeof p.gps_lon === 'number';
}

/** "1 foto" / "34 foto's" (nl) — "1 photo" / "34 photos" (en). */
export function photoCount(n: number): string {
  if (getLocale() === 'en') return n === 1 ? '1 photo' : `${n} photos`;
  return n === 1 ? '1 foto' : `${n} foto's`;
}

/** Where new photos end up on a drive, with an example date. */
export function folderExample(settings: { folder_structure?: string; folder_template?: string } | null): string {
  const month = getLocale() === 'en' ? 'December' : 'december';
  switch (settings?.folder_structure ?? 'year-monthname-day') {
    case 'custom':
      return settings?.folder_template ?? '';
    case 'year-monthname':
      return `Foto's / 2026 / ${month}`;
    default:
      return `Foto's / 2026 / ${month} / 24 ${month} 2026`;
  }
}

/** Escape HTML for tiny inline SVG placeholders. */
export function escapeXml(s: string): string {
  return s.replace(/[<>&"']/g, (c) => ({ '<': '&lt;', '>': '&gt;', '&': '&amp;', '"': '&quot;', "'": '&apos;' }[c] as string));
}

/** Builds a calm SVG placeholder as a data URL (used by the browser mock and missing-thumb fallback). */
export function placeholderPhoto(opts: { label: string; sub?: string; color?: string; w?: number; h?: number }): string {
  const { label, sub, color = '#2F6F73', w = 1200, h = 800 } = opts;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">
  <defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
    <stop offset="0" stop-color="${color}"/><stop offset="1" stop-color="#1b3b3e"/>
  </linearGradient></defs>
  <rect width="${w}" height="${h}" fill="url(#g)"/>
  <circle cx="${w * 0.78}" cy="${h * 0.24}" r="${h * 0.11}" fill="#F4D58D" opacity="0.9"/>
  <path d="M0 ${h} L${w * 0.3} ${h * 0.52} L${w * 0.52} ${h * 0.74} L${w * 0.68} ${h * 0.58} L${w} ${h * 0.86} L${w} ${h} Z" fill="#0f2a2c" opacity="0.55"/>
  <text x="${w * 0.06}" y="${h * 0.86}" font-family="Segoe UI, sans-serif" font-size="${Math.round(h * 0.075)}" font-weight="600" fill="#F6F3EC">${escapeXml(label)}</text>
  ${sub ? `<text x="${w * 0.06}" y="${h * 0.93}" font-family="Segoe UI, sans-serif" font-size="${Math.round(h * 0.042)}" fill="#D8E5E2">${escapeXml(sub)}</text>` : ''}
</svg>`;
  return 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg);
}

export const VIDEO_EXTS = ['mp4', 'm4v', 'mov', 'webm', 'avi', 'mkv', 'wmv', 'mts', 'm2ts', '3gp', '3g2', 'mpg', 'mpeg', 'flv'];
export const RAW_EXTS = ['dng', 'cr2', 'cr3', 'nef', 'arw', 'orf', 'rw2', 'raf', 'pef', 'srw', '3fr', 'iiq', 'x3f'];
export const HEIC_EXTS = ['heic', 'heif', 'avif'];

/** Whether a file extension is a camera RAW format (preview comes from the embedded JPEG). */
export function isRawExt(ext: string | null | undefined): boolean {
  return !!ext && RAW_EXTS.includes(ext.toLowerCase());
}

/** Whether a file extension is HEIC/HEIF/AVIF. */
export function isHeicExt(ext: string | null | undefined): boolean {
  return !!ext && HEIC_EXTS.includes(ext.toLowerCase());
}

/** Human-readable file format, e.g. `JPEG`, `RAW · CR2`, `HEIC`, `MP4`. */
export function formatName(ext: string | null | undefined): string {
  const e = (ext ?? '').toLowerCase();
  if (!e) return '—';
  if (isRawExt(e)) return `RAW · ${e.toUpperCase()}`;
  if (e === 'jpg' || e === 'jpeg') return 'JPEG';
  if (e === 'tif' || e === 'tiff') return 'TIFF';
  return e.toUpperCase();
}

/** Whether a file extension is a video format Kiekbuddy shows in the library. */
export function isVideoExt(ext: string | null | undefined): boolean {
  return !!ext && VIDEO_EXTS.includes(ext.toLowerCase());
}

/** Volume display name: custom worker name, else label, else "Drive X". Empty,
 *  "." and ".." labels are placeholders and fall back to the drive letter. */
export function volumeDisplayName(
  v: { worker_name?: string | null; label?: string | null; last_letter?: string | null },
  fallback: string,
): string {
  const pick = (s: string | null | undefined) => {
    const t = (s ?? '').trim();
    return t && t !== '.' && t !== '..' ? t : '';
  };
  const named = pick(v.worker_name) || pick(v.label);
  if (named) return named;
  const letter = (v.last_letter ?? '').trim().replace(/:$/, '');
  return letter ? `${fallback} ${letter}` : fallback;
}

export function volumeLabel(v: { label?: string | null }): string {
  const t = (v.label ?? '').trim();
  return t === '.' || t === '..' ? '' : t;
}

/** Bigger than any memory card or stick: a drive photos are kept on. */
const CARD_MAX = 256e9;

/** Something photos come from: a card, or a small drive that is not one of the user's own. */
export function isPhotoSource(v: ConnectedVolume, settings: Settings | null): boolean {
  if (!v.online) return false;
  if (v.looks_like_card) return true;
  const own = v.volume.id === settings?.destination_volume_id || !!settings?.index_volumes.includes(v.volume.id);
  return v.volume.is_removable && !own && v.volume.capacity_bytes > 0 && v.volume.capacity_bytes <= CARD_MAX;
}
