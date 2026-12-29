declare const __APP_VERSION__: string;

// In-browser mock backend. Mirrors the Rust core's behaviour closely enough to
// click through every screen without Tauri: gallery, viewer, ingest wizard,
// duplicates, undo, eject, drives and settings.
import { ApiError } from './types';
import type {
  ActivePlan, Album, Backend, CardPhoto, CardScan, ConflictItem, ConnectedVolume, Drive,
  DriveCapacity, EventItem, FolderDrive, FolderInfo, FolderNode, IngestPlan, Job, JobItem, JobView, LibraryFolder, LibraryItem, LibraryOverview,
  Photo, PhotoFilter, Plan, PlanProposal, PlanYear, Question, RunOutcome, ScanStats, Settings,
  UndoReport, YearSize,
} from './types';
import { formatDate, placeholderPhoto, isVideoExt } from './format';
import { DEMO_VIDEO_DATA_URL } from './mock-video';

const GIB = 1024 ** 3;
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const nowIso = () => new Date().toISOString().replace(/\.\d+Z$/, 'Z');

function pad(n: number): string {
  return n < 10 ? `0${n}` : `${n}`;
}
function iso(y: number, m: number, d: number, h = 10, mi = 0): string {
  return `${y}-${pad(m)}-${pad(d)}T${pad(h)}:${pad(mi)}:00`;
}

interface MockState {
  volumes: ConnectedVolume[];
  photos: LibraryItem[];
  albums: Album[];
  drives: Drive[];
  activePlan: ActivePlan | null;
  planEntries: Map<number, PlanYear[]>;
  events: EventItem[];
  jobs: JobView[];
  settings: Settings;
  pin: string | null;
  nextPhotoId: number;
  nextAlbumId: number;
  nextJobId: number;
  nextEventId: number;
  nextPlanId: number;
  cardPhotos: Map<string, CardPhoto[]>;
  cardData: Map<string, string>;
  imageData: Map<number, string>;
  nextDriveSeq: number;
}

const PALETTE = ['#2F6F73', '#7A5C3E', '#5B6C8A', '#8A5B6C', '#4F7A5B', '#8A7A3F', '#3E6E8A', '#6A5A8A'];

function mkVolume(id: string, label: string, worker_name: string | null, online: boolean, opts: Partial<ConnectedVolume['volume']> = {}, looksLikeCard = false): ConnectedVolume {
  return {
    online,
    looks_like_card: looksLikeCard,
    volume: {
      id, serial: null, label, worker_name, fs: 'NTFS',
      capacity_bytes: 500 * GIB, free_bytes: 180 * GIB, connected: online,
      last_letter: 'D', last_seen_at: nowIso(), is_removable: true,
      ...opts,
    },
  };
}

export function createMockBackend(): Backend {
  // ---- helper builders ----------------------------------------------------
  let photoCounter = 0;
  const photos: LibraryItem[] = [];
  const imageData = new Map<number, string>();

  function addPhoto(opts: {
    volume: ConnectedVolume; rel_dir: string; filename: string; taken: string | null;
    album_ids?: number[]; gps?: [number, number]; colorIndex?: number; preview_cached?: boolean;
    volumeOnline?: boolean; volumeName?: string | null; id?: number;
  }): LibraryItem {
    const id = opts.id ?? ++photoCounter;
    if (opts.id) photoCounter = Math.max(photoCounter, opts.id);
    const ext = opts.filename.split('.').pop()!.toLowerCase();
    const colors = mediaColor(opts.colorIndex ?? id);
    const photo: Photo = {
      id,
      volume_id: opts.volume.volume.id,
      rel_path: `${opts.rel_dir}/${opts.filename}`,
      filename: opts.filename,
      ext,
      size_bytes: 2_400_000 + id * 133_777,
      mtime_ns: 0,
      taken_local: opts.taken,
      taken_year: opts.taken ? Number(opts.taken.slice(0, 4)) : null,
      taken_month: opts.taken ? Number(opts.taken.slice(5, 7)) : null,
      date_source: opts.taken ? 'exif' : 'none',
      partial_hash: `mockpart-${id}`,
      content_hash: `mockfull-${id}`,
      gps_lat: opts.gps ? opts.gps[0] : null,
      gps_lon: opts.gps ? opts.gps[1] : null,
      thumb_state: 'ready',
      missing: false,
      album_ids: opts.album_ids ?? [],
      first_seen_at: nowIso(),
      last_seen_at: nowIso(),
    };
    const online = opts.volumeOnline ?? opts.volume.online;
    const item: LibraryItem = {
      photo,
      volume_name: opts.volumeName ?? opts.volume.volume.worker_name ?? opts.volume.volume.label,
      volume_online: online,
      album_names: [],
      preview_cached: opts.preview_cached ?? online,
    };
    photos.push(item);
    imageData.set(id, placeholderPhoto({
      label: `Foto ${id}`,
      sub: opts.taken ? formatDate(opts.taken) : 'Onbekende datum',
      color: colors,
      w: 1600, h: 1100,
    }));
    return item;
  }

  function mediaColor(i: number): string {
    return PALETTE[i % PALETTE.length];
  }

  // ---- seed state ----------------------------------------------------------
  const volA = mkVolume('fake:A', 'Foto-HDD 1', 'Schijf A', true, { last_letter: 'D' });
  const volB = mkVolume('fake:B', 'Foto-HDD 2', 'Schijf B', true, { last_letter: 'E' });
  const volC = mkVolume('fake:C', 'Seagate 4TB', 'Schijf C', false, { last_letter: 'F' });
  const volCard = mkVolume('fake:card', 'SD-kaart', null, true, { last_letter: 'G', fs: 'FAT32', free_bytes: 14 * GIB, capacity_bytes: 32 * GIB }, true);
  const volumes: ConnectedVolume[] = [volCard, volA, volB, volC];
  // For trying things out in the browser: `?nl` for Dutch, `?card-later` puts the
  // card in after 8 seconds. Both together: `?nl&card-later`.
  const options = new URLSearchParams(location.search);
  if (options.has('card-later')) {
    volCard.online = false;
    setTimeout(() => (volCard.online = true), 8000);
  }

  const albums: Album[] = [
    { id: 1, name: 'Vakantie Frankrijk 2024', origin: 'worker', created_at: nowIso(), photo_count: 0 },
    { id: 2, name: 'Familie', origin: 'worker', created_at: nowIso(), photo_count: 0 },
    { id: 3, name: 'Wandelen 2025', origin: 'worker', created_at: nowIso(), photo_count: 0 },
  ];
  let nextAlbumId = 4;

  const paris: [number, number] = [48.8584, 2.2945];
  // 2024 on Schijf A
  addPhoto({ volume: volA, rel_dir: "Foto's/2024/2024-03", filename: 'IMG_2401.JPG', taken: iso(2024, 3, 9, 14, 12), album_ids: [2], colorIndex: 0 });
  addPhoto({ volume: volA, rel_dir: "Foto's/2024/2024-04", filename: 'IMG_2410.JPG', taken: iso(2024, 4, 21, 11, 5), album_ids: [2], colorIndex: 1 });
  addPhoto({ volume: volA, rel_dir: "Foto's/2024/2024-05", filename: 'IMG_2420.JPG', taken: iso(2024, 5, 3, 16, 40), colorIndex: 2 });
  addPhoto({ volume: volA, rel_dir: "Foto's/2024/2024-07", filename: 'IMG_2431.JPG', taken: iso(2024, 7, 14, 10, 22), album_ids: [1], gps: paris, colorIndex: 3 });
  addPhoto({ volume: volA, rel_dir: "Foto's/2024/2024-07", filename: 'IMG_2432.JPG', taken: iso(2024, 7, 14, 10, 24), album_ids: [1], gps: paris, colorIndex: 4 });
  addPhoto({ volume: volA, rel_dir: "Foto's/2024/2024-07", filename: 'IMG_2433.JPG', taken: iso(2024, 7, 15, 15, 2), album_ids: [1], gps: paris, colorIndex: 5 });
  addPhoto({ volume: volA, rel_dir: "Foto's/2024/2024-07", filename: 'IMG_2434.JPG', taken: iso(2024, 7, 16, 9, 48), album_ids: [1], gps: paris, colorIndex: 6 });
  addPhoto({ volume: volA, rel_dir: "Foto's/2024/2024-08", filename: 'IMG_2440.JPG', taken: iso(2024, 8, 2, 13, 30), colorIndex: 7 });
  // 1 unknown date on Schijf A
  addPhoto({ volume: volA, rel_dir: "Foto's/Onbekende datum", filename: 'onbekend_01.JPG', taken: null, colorIndex: 1 });
  // 2025 on Schijf B
  addPhoto({ volume: volB, rel_dir: "Foto's/2025/2025-02", filename: 'IMG_2501.JPG', taken: iso(2025, 2, 11, 9, 15), album_ids: [2], colorIndex: 2 });
  addPhoto({ volume: volB, rel_dir: "Foto's/2025/2025-05", filename: 'IMG_2510.JPG', taken: iso(2025, 5, 25, 14, 5), album_ids: [3], colorIndex: 3 });
  addPhoto({ volume: volB, rel_dir: "Foto's/2025/2025-05", filename: 'IMG_2511.JPG', taken: iso(2025, 5, 25, 14, 22), album_ids: [3], colorIndex: 4 });
  addPhoto({ volume: volB, rel_dir: "Foto's/2025/2025-08", filename: 'IMG_2520.JPG', taken: iso(2025, 8, 9, 17, 40), colorIndex: 5 });
  addPhoto({ volume: volB, rel_dir: "Foto's/2025/2025-12", filename: 'IMG_2530.JPG', taken: iso(2025, 12, 24, 19, 0), album_ids: [2], colorIndex: 6 });
  // 2026 on Schijf B
  addPhoto({ volume: volB, rel_dir: "Foto's/2026/2026-01", filename: 'IMG_2601.JPG', taken: iso(2026, 1, 6, 12, 30), colorIndex: 7 });
  addPhoto({ volume: volB, rel_dir: "Foto's/2026/2026-04", filename: 'IMG_2610.JPG', taken: iso(2026, 4, 18, 15, 10), colorIndex: 0 });
  addPhoto({ volume: volB, rel_dir: "Foto's/2026/2026-05", filename: 'IMG_2620.JPG', taken: iso(2026, 5, 30, 11, 45), colorIndex: 1 });
  const dupTarget = addPhoto({ volume: volB, rel_dir: "Foto's/2026/2026-07", filename: 'IMG_2630.JPG', taken: iso(2026, 7, 15, 10, 10), colorIndex: 2 });
  addPhoto({ volume: volB, rel_dir: "Foto's/2026/2026-07", filename: 'IMG_2631.JPG', taken: iso(2026, 7, 18, 16, 20), gps: [52.3676, 4.9041], colorIndex: 3 });
  // one photo on the offline drive C (preview cached so it stays viewable)
  addPhoto({ volume: volC, rel_dir: "Foto's/2026/2026-03", filename: 'IMG_2605.JPG', taken: iso(2026, 3, 21, 10, 0), colorIndex: 4, preview_cached: true, volumeOnline: false, volumeName: 'Schijf C' });

  // duplicate target has the same content hash as the card duplicate below
  dupTarget.photo.content_hash = 'mockfull-dup-2630';
  dupTarget.photo.partial_hash = 'mockpart-dup-2630';

  // ---- a big, realistic collection: 200+ more photos over 2019–2026 ----------
  // 2019–2024 live on Schijf A, 2025–2026 on Schijf B, a few on the offline Schijf C.
  let extraSeq = 100;
  function addYear(vol: ConnectedVolume, y: number, count: number, seed: number, offline = false) {
    for (let k = 0; k < count; k++) {
      extraSeq++;
      const m = ((Math.floor(k * 7 / 3) + seed) % 12) + 1;
      const d = ((k * 11 + 3) % 27) + 1;
      addPhoto({
        volume: vol,
        rel_dir: `Foto's/${y}/${y}-${pad(m)}`,
        filename: `IMG_${y}_${String(k + 1).padStart(3, '0')}.JPG`,
        taken: iso(y, m, d, 9 + (k % 9), (k * 7) % 60),
        colorIndex: extraSeq,
        preview_cached: offline ? true : undefined,
        volumeOnline: offline ? false : undefined,
        volumeName: offline ? 'Schijf C' : undefined,
      });
    }
  }
  for (const [y, c] of [[2019, 22], [2020, 24], [2021, 20], [2022, 26], [2023, 24], [2024, 18]] as [number, number][]) addYear(volA, y, c, y);
  for (const [y, c] of [[2025, 22], [2026, 18]] as [number, number][]) addYear(volB, y, c, y);
  for (const [y, c] of [[2022, 6], [2024, 6]] as [number, number][]) addYear(volC, y, c, y + 3, true);
  // Two videos in the library: badge "▶ Video" on the tile, played in the viewer.
  addPhoto({ volume: volB, rel_dir: "Foto's/2026/2026-06", filename: 'VID_20260601.MP4', taken: iso(2026, 6, 1, 14, 0), colorIndex: 5 });
  addPhoto({ volume: volA, rel_dir: "Foto's/2023/2023-07", filename: 'VID_20230715.MP4', taken: iso(2023, 7, 15, 11, 30), colorIndex: 6 });

  // ---- card photos -----------------------------------------------------------
  const cardPhotos = new Map<string, CardPhoto[]>([
    ['fake:card', [
      mkCard('DCIM/100CANON/IMG_2701.JPG', 2026, 7, 14, 10, 0, 'part-2701', null),
      mkCard('DCIM/100CANON/IMG_2702.JPG', 2026, 7, 14, 10, 5, 'part-2702', null),
      mkCard('DCIM/100CANON/IMG_2630.JPG', 2026, 7, 15, 10, 10, 'mockpart-dup-2630', null),
      mkCard('DCIM/100CANON/IMG_2588.JPG', 2025, 9, 1, 12, 30, 'part-2588', null),
      mkCard('DCIM/100CANON/geen_datum.png', null, null, null, null, null, 'part-unknown', 'png'),
    ]],
  ]);
  // A typical card is not 5 photos but hundreds: add 235 more (about 26 from 2025, the rest 2026).
  {
    const list = cardPhotos.get('fake:card')!;
    for (let k = 0; k < 235; k++) {
      const is2025 = k % 9 === 0;
      const y = is2025 ? 2025 : 2026;
      const m = is2025 ? 8 + (k % 2) : 7;
      const d = 5 + (k % 22);
      list.push(mkCard(`DCIM/101CANON/IMG_${3000 + k}.JPG`, y, m, d, 9 + (k % 10), (k * 13) % 60, `part-extra-${k}`, null));
    }
    // two videos on the card as well
    list.push(mkCard('DCIM/101CANON/VID_2701.MP4', 2026, 7, 14, 10, 2, 'part-vid-2701', 'mp4'));
    list.push(mkCard('DCIM/101CANON/VID_2580.MP4', 2025, 9, 1, 12, 40, 'part-vid-2580', 'mp4'));
  }
  const cardData = new Map<string, string>();
  for (const [volId, list] of cardPhotos) {
    for (const p of list) {
      cardData.set(`${volId}|${p.rel_path}`, placeholderPhoto({
        label: p.filename,
        sub: p.taken_local ? formatDate(p.taken_local) : 'Geen datum',
        color: mediaColor(p.rel_path.length),
        w: 1200, h: 800,
      }));
    }
  }
  function mkCard(rel_path: string, y: number | null, m: number | null, d: number | null, h: number | null, mi: number | null, partial: string, extOverride: string | null): CardPhoto {
    const filename = rel_path.split('/').pop()!;
    const ext = extOverride ?? filename.split('.').pop()!.toLowerCase();
    const taken = y !== null && m !== null && d !== null ? iso(y, m, d, h ?? 10, mi ?? 0) : null;
    return {
      rel_path, filename, ext, size_bytes: 2_600_000 + rel_path.length * 999,
      taken_local: taken, taken_year: y, taken_month: m,
      date_source: taken ? 'exif' : 'none', partial_hash: partial, gps_lat: null, gps_lon: null, is_video: false,
    };
  }

  // ---- drives and active plan -------------------------------------------------
  const drives: Drive[] = [
    { key: 'A', display_name: 'Schijf A', volume_id: 'fake:A', physical_label: 'A · 2024', active: true },
    { key: 'B', display_name: 'Schijf B', volume_id: 'fake:B', physical_label: 'B · 2025–2026', active: true },
    { key: 'C', display_name: 'Schijf C', volume_id: 'fake:C', physical_label: null, active: false },
    { key: 'D', display_name: 'Schijf D', volume_id: null, physical_label: null, active: false },
    { key: 'E', display_name: 'Schijf E', volume_id: null, physical_label: null, active: false },
    { key: 'F', display_name: 'Schijf F', volume_id: null, physical_label: null, active: false },
  ];
  let activePlan: ActivePlan | null = {
    plan: { id: 1, created_at: nowIso(), approved_at: nowIso(), status: 'approved', active: true },
    years: [
      { year_key: '2024', year: 2024, drive_key: 'A', est_bytes: 120 * GIB },
      { year_key: '2025', year: 2025, drive_key: 'B', est_bytes: 90 * GIB },
      { year_key: '2026', year: 2026, drive_key: 'B', est_bytes: 40 * GIB },
      { year_key: 'unknown', year: null, drive_key: 'B', est_bytes: 2 * GIB },
    ],
  };
  const events: EventItem[] = [];
  const jobs: JobView[] = [];
  let nextJobId = 1;
  let nextEventId = 1;
  let nextPlanId = 2;
  const planEntries = new Map<number, PlanYear[]>();
  const settings: Settings = {
    worker_name: 'Sam', language: options.has('nl') ? 'nl' : 'en', worker_email: 'beheerder@example.nl', slideshow_seconds: 5,
    slideshow_loop: true, viewer_filmstrip: false, autostart: true, index_roots: [], inbox_name: "New photos",
    index_volumes: ['fake:A', 'fake:B'], index_roots_by_volume: {}, destination_volume_id: 'fake:B',
    ingest_volume_id: null,
    folder_structure: 'year-monthname-day',
    folder_template: "Foto's/YYYY/MMMM/DD MMMM YYYY",
  };
  // `?update=0.1.1` in the browser URL makes the mock offer an update (to preview the Updates card).
  const mockUpdateVersion =
    typeof window !== 'undefined' ? new URLSearchParams(window.location.search).get('update') : null;
  // `?lang=nl` in the browser URL previews the Dutch UI in the mock (English is the default).
  if (typeof window !== 'undefined') {
    const q = new URLSearchParams(window.location.search).get('lang');
    if (q) settings.language = q.toLowerCase().startsWith('nl') ? 'nl' : 'en';
  }
  settings.inbox_name = settings.language === 'nl' ? "Nieuwe foto's" : 'New photos';
  // `?pin=2468` in the browser URL pre-sets a worker PIN so the PIN gate can be reviewed without persistence.
  let pin: string | null =
    typeof window !== 'undefined' ? new URLSearchParams(window.location.search).get('pin') : null;
  const questions: Question[] = [];
  let nextQuestionId = 1;
  const logLines: string[] = [
    `${nowIso()} [INFO] --- Kiekbuddy ${__APP_VERSION__} started (browser mock) ---`,
    `${nowIso()} [INFO] volumes refreshed: 4 found (3 online), cards: SD-kaart`,
    `${nowIso()} [INFO] index finished for volume fake:B: 21 photos, 0 missing, 0 without date, errors: 0`,
  ];
  function logLine(level: string, msg: string) {
    logLines.push(`${nowIso()} [${level}] ${msg}`);
    if (logLines.length > 500) logLines.splice(0, logLines.length - 500);
  }

  function addEvent(event_type: string, job_id: string | null, payload: unknown = {}) {
    events.unshift({ id: nextEventId++, job_id, event_type, payload_json: JSON.stringify(payload), created_at: nowIso() });
  }
  addEvent('index_done', null, { volume_id: 'fake:A', photos: 9 });

  function isCardLike(v: ConnectedVolume): boolean {
    if (v.looks_like_card) return true;
    return !!settings.ingest_volume_id && v.volume.id === settings.ingest_volume_id;
  }
  const albumById = (id: number | null | undefined) => albums.find((a) => a.id === id) ?? null;
  function albumNames(ids: number[]): string[] {
    return ids.map((id) => albumById(id)?.name).filter((x): x is string => !!x);
  }
  function refreshAlbumCounts() {
    for (const a of albums) {
      a.photo_count = photos.filter((p) => p.photo.album_ids.includes(a.id)).length;
    }
    for (const p of photos) p.album_names = albumNames(p.photo.album_ids);
  }
  refreshAlbumCounts();

  function sortedPhotos(): LibraryItem[] {
    return [...photos].sort((a, b) => {
      const ta = a.photo.taken_local, tb = b.photo.taken_local;
      if (ta === tb) return b.photo.id - a.photo.id;
      if (!ta) return 1;
      if (!tb) return -1;
      return tb.localeCompare(ta);
    });
  }

  function filterPhotos(f: PhotoFilter): LibraryItem[] {
    let list = sortedPhotos();
    if (f.album_id != null) list = list.filter((p) => p.photo.album_ids.includes(f.album_id!));
    if (f.volume_id) list = list.filter((p) => p.photo.volume_id === f.volume_id);
    if (f.unknown_date) list = list.filter((p) => p.photo.taken_year == null);
    else {
      if (f.year != null) list = list.filter((p) => p.photo.taken_year === f.year);
      if (f.month != null) list = list.filter((p) => p.photo.taken_month === f.month);
      if (f.day != null && f.year != null && f.month != null) {
        const prefix = `${f.year}-${String(f.month).padStart(2, '0')}-${String(f.day).padStart(2, '0')}`;
        list = list.filter((p) => (p.photo.taken_local ?? '').slice(0, 10) === prefix);
      }
    }
    if (f.folder != null) {
      const prefix = f.folder.replace(/^\/+|\/+$/g, '').replace(/\\/g, '/').toLowerCase();
      list = list.filter((p) => {
        const key = p.photo.rel_path.replace(/\\/g, '/').toLowerCase();
        if (!prefix) return f.folder_direct ? !key.includes('/') : true;
        if (!key.startsWith(`${prefix}/`)) return false;
        if (f.folder_direct) return !key.slice(prefix.length + 1).includes('/');
        return true;
      });
    }
    if (f.search && f.search.trim()) {
      const q = f.search.trim().toLowerCase();
      list = list.filter((p) => p.photo.filename.toLowerCase().includes(q) || p.photo.rel_path.toLowerCase().includes(q) || p.album_names.some((n) => n.toLowerCase().includes(q)));
    }
    const offset = f.offset ?? 0;
    const limit = f.limit ?? 400;
    return list.slice(offset, offset + limit);
  }

  function targetForYear(year: number | null, destination_volume_id: string | null = null): { drive: Pick<Drive, 'display_name'>; vol: ConnectedVolume } | { error: { code: string; message: string; detail?: string } } {
    const destId = destination_volume_id || settings.destination_volume_id;
    if (destId) {
      const vol = volumes.find((v) => v.volume.id === destId);
      const name = vol ? (vol.volume.worker_name ?? vol.volume.label) : 'Destination drive';
      if (!vol) return { error: { code: 'drive_missing', message: `Connect ${name} to save these photos.`, detail: name } };
      if (!vol.online) return { error: { code: 'drive_missing', message: `Connect ${name} to save these photos.`, detail: name } };
      return { drive: { display_name: name }, vol };
    }
    if (!activePlan) return { error: { code: 'no_plan', message: 'No destination has been chosen yet. Ask the administrator to pick a drive in Settings.' } };
    const key = year == null ? 'unknown' : String(year);
    const entry = activePlan.years.find((y) => y.year_key === key);
    if (!entry) {
      return { error: { code: 'year_not_in_plan', message: year == null
        ? 'Photos without a date do not fit in the drive plan yet. Ask the administrator to adjust the plan.'
        : `Photos from ${year} do not fit in the drive plan yet. Ask the administrator to adjust the plan.`, detail: year == null ? undefined : String(year) } };
    }
    const drive = drives.find((d) => d.key === entry.drive_key);
    if (!drive || !drive.volume_id) return { error: { code: 'drive_missing', message: 'This drive has not been linked yet. Ask the administrator to set up the plan.' } };
    const vol = volumes.find((v) => v.volume.id === drive.volume_id);
    if (!vol || !vol.online) {
      const name = vol ? (vol.volume.worker_name ?? vol.volume.label) : drive.display_name;
      return { error: { code: 'drive_missing', message: `Connect ${name} to save these photos.`, detail: name } };
    }
    return { drive, vol };
  }

  function destRelPath(photo: CardPhoto, folder: string | null): string {
    if (folder) return `${folder}/${photo.filename}`;
    if (!photo.taken_local) return `Foto's/Onbekende datum/${photo.filename}`;
    const [y, m, d] = photo.taken_local.slice(0, 10).split('-');
    const month = new Date(Number(y), Number(m) - 1, 1).toLocaleString(settings.language === 'nl' ? 'nl-NL' : 'en-GB', { month: 'long' });
    return `Foto's/${y}/${month}/${d} ${month} ${y}/${photo.filename}`;
  }

  function computePlan(volume_id: string, selected: string[] | null, album_id: number | null, destination_volume_id: string | null = null, folder: string | null = null): { plan: IngestPlan; planned: { rel_path: string; dest_volume_id: string; dest_rel_path: string; photo: CardPhoto }[] } {
    const all = cardPhotos.get(volume_id) ?? [];
    const set = selected ? new Set(selected) : null;
    const chosen = set ? all.filter((p) => set.has(p.rel_path)) : all;
    const conflicts: ConflictItem[] = [];
    const issues: IngestPlan['issues'] = [];
    const planned: { rel_path: string; dest_volume_id: string; dest_rel_path: string; photo: CardPhoto }[] = [];
    const targets: string[] = [];
    for (const p of chosen) {
      const existing = photos.find((x) => x.photo.partial_hash === p.partial_hash || x.photo.content_hash === p.partial_hash);
      if (existing) {
        conflicts.push({
          rel_path: p.rel_path, filename: p.filename, size_bytes: p.size_bytes,
          existing_photo_id: existing.photo.id, existing_rel_path: existing.photo.rel_path,
          existing_album: existing.album_names[0] ?? null,
        });
      }
      const t = targetForYear(p.taken_year, destination_volume_id);
      if ('error' in t) {
        issues.push({ rel_path: p.rel_path, filename: p.filename, code: t.error.code, message: t.error.message, detail: t.error.detail ?? null });
      } else {
        const vname = t.vol.volume.worker_name ?? t.vol.volume.label;
        const label = vname === t.drive.display_name ? vname : `${t.drive.display_name} · ${vname}`;
        if (!targets.includes(label)) targets.push(label);
        planned.push({ rel_path: p.rel_path, dest_volume_id: t.vol.volume.id, dest_rel_path: destRelPath(p, folder), photo: p });
      }
    }
    const known = new Set(conflicts.map((c) => c.rel_path));
    const perFolder = new Map<string, number>();
    for (const x of planned) {
      if (known.has(x.rel_path)) continue;
      const dir = x.dest_rel_path.split('/').slice(0, -1).join('/');
      perFolder.set(dir, (perFolder.get(dir) ?? 0) + 1);
    }
    const folders = [...perFolder].sort(([a], [b]) => a.localeCompare(b)).map(([path, n]) => ({
      path, photos: n, exists: photos.some((x) => x.photo.volume_id === destination_volume_id && x.photo.rel_path.startsWith(`${path}/`)),
    }));
    const plan: IngestPlan = {
      folders,
      volume_id, album: albumById(album_id), selected_count: chosen.length,
      target_summary: targets.join(' en ') || '—', conflicts, batch_duplicates: [],
      issues, can_start: issues.length === 0 && chosen.length > 0,
    };
    return { plan, planned };
  }

  // ---- backend implementation -------------------------------------------------
  const backend: Backend = {
    async app_overview(): Promise<LibraryOverview> {
      refreshAlbumCounts();
      const yearsMap = new Map<number, number>();
      const monthsMap = new Map<string, number>();
      const daysMap = new Map<string, number>();
      for (const p of photos) {
        if (p.photo.taken_year != null) yearsMap.set(p.photo.taken_year, (yearsMap.get(p.photo.taken_year) ?? 0) + 1);
        if (p.photo.taken_year != null && p.photo.taken_month != null) {
          const key = `${p.photo.taken_year}-${p.photo.taken_month}`;
          monthsMap.set(key, (monthsMap.get(key) ?? 0) + 1);
          const day = Number((p.photo.taken_local ?? '').slice(8, 10));
          if (day > 0) daysMap.set(`${key}-${day}`, (daysMap.get(`${key}-${day}`) ?? 0) + 1);
        }
      }
      const months: [number, number, number][] = [...monthsMap.entries()]
        .map(([key, count]) => {
          const [y, m] = key.split('-').map(Number);
          return [y, m, count] as [number, number, number];
        })
        .sort((a, b) => b[0] - a[0] || b[1] - a[1]);
      const days: [number, number, number, number][] = [...daysMap.entries()]
        .map(([key, count]) => {
          const [y, m, d] = key.split('-').map(Number);
          return [y, m, d, count] as [number, number, number, number];
        })
        .sort((a, b) => b[0] - a[0] || b[1] - a[1] || b[2] - a[2]);
      return {
        total_photos: photos.length,
        open_questions: questions.filter((q) => !q.resolved_at).length,
        album_count: albums.length,
        volumes: volumes.map((v) => ({ ...v, looks_like_card: isCardLike(v), volume: { ...v.volume, connected: v.online } })),
        active_plan: activePlan,
        drives,
        years: [...yearsMap.entries()].sort((a, b) => b[0] - a[0]),
        months,
        days,
        unknown_date_count: photos.filter((p) => p.photo.taken_year == null).length,
      };
    },
    async refresh_volumes() {
      return volumes.map((v) => ({ ...v, looks_like_card: isCardLike(v), volume: { ...v.volume, connected: v.online } }));
    },
    async library(filter) {
      return filterPhotos(filter).map((i) => ({ ...i, photo: { ...i.photo }, album_names: albumNames(i.photo.album_ids) }));
    },
    async viewer_context(filter, limit = 2000) {
      return filterPhotos({ ...filter, limit, offset: 0 }).map((p) => p.photo.id);
    },
    async folder_drives() {
      const counts = new Map<string, number>();
      for (const p of photos) counts.set(p.photo.volume_id, (counts.get(p.photo.volume_id) ?? 0) + 1);
      const out: FolderDrive[] = [];
      for (const v of volumes) {
        const count = counts.get(v.volume.id) ?? 0;
        if (!count) continue;
        out.push({
          volume_id: v.volume.id,
          name: v.volume.worker_name ?? v.volume.label,
          photo_count: count,
          online: v.online,
        });
      }
      out.sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
      return out;
    },
    async folder_listing(volume_id, rel_path = null) {
      const rel = (rel_path ?? '').replace(/^\/+|\/+$/g, '').replace(/\\/g, '/');
      const curComps = rel ? rel.split('/').length : 0;
      const prefix = rel ? `${rel.toLowerCase()}/` : '';
      const map = new Map<string, LibraryFolder>();
      let direct = 0;
      let total = 0;
      for (const item of photos) {
        if (item.photo.volume_id !== volume_id) continue;
        const path = item.photo.rel_path.replace(/\\/g, '/');
        const key = path.toLowerCase();
        if (!key.startsWith(prefix)) continue;
        const comps = path.split('/');
        const folderCount = comps.length - 1;
        if (folderCount < curComps) continue;
        total++;
        if (folderCount === curComps) { direct++; continue; }
        const childName = comps[curComps];
        if (!childName) continue;
        const childRel = rel ? `${rel}/${childName}` : childName;
        const mapKey = childRel.toLowerCase();
        let f = map.get(mapKey);
        if (!f) {
          f = { name: childName, rel_path: childRel, photo_count: 0, has_children: false };
          map.set(mapKey, f);
        }
        f.photo_count++;
        if (folderCount > curComps + 1) f.has_children = true;
      }
      const folders = [...map.values()].sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
      const parent = rel === '' ? null : rel.includes('/') ? rel.slice(0, rel.lastIndexOf('/')) : '';
      return {
        volume_id,
        rel_path: rel,
        parent,
        folders,
        direct_photo_count: direct,
        total_photo_count: total,
      };
    },
    async library_by_ids(ids) {
      const byId = new Map(photos.map((p) => [p.photo.id, p] as const));
      return ids
        .map((id) => byId.get(id))
        .filter((p): p is LibraryItem => !!p)
        .map((i) => ({ ...i, photo: { ...i.photo }, album_names: albumNames(i.photo.album_ids) }));
    },
    async albums() {
      refreshAlbumCounts();
      return albums.map((a) => ({ ...a }));
    },
    async create_album(name, origin = 'client') {
      const clean = name.trim();
      if (!clean) throw new ApiError('album name is empty', 'invalid_input');
      const existing = albums.find((a) => a.name.toLowerCase() === clean.toLowerCase());
      if (existing) return { ...existing };
      const a: Album = { id: nextAlbumId++, name: clean, origin, created_at: nowIso(), photo_count: 0 };
      albums.push(a);
      addEvent('album_created', null, { name: clean });
      return { ...a };
    },
    async find_similar_album(name) {
      const norm = (s: string) => s.toLowerCase().normalize('NFD').replace(/[^a-z0-9]/g, '');
      const key = norm(name);
      if (!key) return null;
      return albums.find((a) => norm(a.name) === key) ?? null;
    },
    async browse_folders(volume_id, rel_path = null) {
      const vol = volumes.find((v) => v.volume.id === volume_id);
      if (!vol || !vol.online) throw new ApiError('the drive is not connected', 'drive_missing');
      const prefix = (rel_path ?? '').replace(/^\/+|\/+$/g, '');
      const allDirs = new Set<string>();
      for (const item of photos) {
        if (item.photo.volume_id !== volume_id) continue;
        const parts = item.photo.rel_path.split('/').slice(0, -1);
        let cur = '';
        for (const part of parts) {
          cur = cur ? `${cur}/${part}` : part;
          allDirs.add(cur);
        }
      }
      if (prefix && !allDirs.has(prefix)) throw new ApiError('folder not found', 'not_found');
      const base = prefix ? `${prefix}/` : '';
      const out: FolderNode[] = [];
      for (const dir of allDirs) {
        if (!dir.startsWith(base)) continue;
        const rest = dir.slice(base.length);
        if (!rest || rest.includes('/')) continue;
        out.push({ name: rest, rel_path: dir, has_children: [...allDirs].some((x) => x.startsWith(`${dir}/`)) });
      }
      out.sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
      return out;
    },
    async photo_folders(volume_id) {
      if (volume_id === 'fake:card') {
        const list = cardPhotos.get('fake:card') ?? [];
        return list.length ? [{ rel_path: 'DCIM', photo_count: list.length }] : [];
      }
      const counts = new Map<string, number>();
      for (const p of photos) {
        if (p.photo.volume_id !== volume_id) continue;
        const top = p.photo.rel_path.split('/')[0] || '';
        if (top) counts.set(top, (counts.get(top) ?? 0) + 1);
      }
      const out: FolderInfo[] = [...counts.entries()].map(([rel_path, photo_count]) => ({ rel_path, photo_count }));
      out.sort((a, b) => b.photo_count - a.photo_count || a.rel_path.localeCompare(b.rel_path));
      return out;
    },
    async scan_volume(volume_id) {
      // `?slowscan=1` makes the mock scan take a moment so the app-wide
      // "Counting photos…" strip/list can be previewed when navigating away.
      if (typeof window !== 'undefined' && new URLSearchParams(window.location.search).has('slowscan')) {
        await new Promise((r) => setTimeout(r, 900));
      }
      const list = volume_id === 'fake:C' ? [] : photos.filter((p) => p.photo.volume_id === volume_id);
      const by_year: Record<string, number> = {};
      for (const p of list) if (p.photo.taken_year != null) by_year[String(p.photo.taken_year)] = (by_year[String(p.photo.taken_year)] ?? 0) + 1;
      addEvent('index_done', null, { volume_id, photos: list.length });
      // `?new-photos`: something was copied outside the app each time it looks.
      const photos_new = options.has('new-photos') && volume_id === settings.index_volumes[0] ? 12 : 0;
      const stats: ScanStats = { photos_seen: list.length, photos_new, photos_unchanged: list.length - photos_new, photos_inserted_or_updated: list.length, missing_marked: 0, unknown_date: list.filter((p) => p.photo.taken_year == null).length, with_gps: list.filter((p) => p.photo.gps_lat != null).length, by_year, errors: [], skipped_locked_dirs: 0 };
      return stats;
    },
    async cleanup_scan(volume_id) {
      const list = volume_id === 'fake:C' ? [] : (cardPhotos.get(volume_id) ?? []);
      if (list.length) return list.map((p) => ({ photo_id: null, rel_path: p.rel_path, filename: p.filename, taken_local: p.taken_local, size_bytes: p.size_bytes, ext: p.ext }));
      // Library drives are listed from the index, like the real app.
      return photos.filter((i) => i.photo.volume_id === volume_id).map(({ photo: p }) => ({ photo_id: p.id, rel_path: p.rel_path, filename: p.filename, taken_local: p.taken_local, size_bytes: p.size_bytes, ext: p.ext }));
    },
    async cleanup_verify(volume_id, rel_paths) {
      return rel_paths.map((rel) => ({ rel_path: rel, filename: rel.split('/').pop() ?? rel, ok: true, reason: 'verified_saved_copy' }));
    },
    async cleanup_remove(volume_id, rel_paths) {
      const list = cardPhotos.get(volume_id) ?? [];
      const remove = new Set(rel_paths);
      cardPhotos.set(volume_id, list.filter((p) => !remove.has(p.rel_path)));
      return { removed: rel_paths, kept: [] };
    },
    async duplicates_scan(volume_id) {
      const list = (cardPhotos.get(volume_id) ?? []).slice(0, 2);
      if (list.length < 2) return [];
      const copies = list.map((p) => ({ rel_path: p.rel_path, filename: p.filename, taken_local: p.taken_local, size_bytes: p.size_bytes }));
      return [{ hash: 'mock-duplicate-hash', copies }];
    },
    async duplicates_rename(volume_id, rel_path, new_name) {
      const dir = rel_path.split('/').slice(0, -1).join('/');
      return dir ? `${dir}/${new_name}` : new_name;
    },
    async duplicates_remove(volume_id, keep_rel, remove_rels) {
      const list = cardPhotos.get(volume_id) ?? [];
      const remove = new Set(remove_rels.filter((r) => r !== keep_rel));
      cardPhotos.set(volume_id, list.filter((p) => !remove.has(p.rel_path)));
      return { removed: [...remove], kept: [] };
    },
    async hold_scan() {},
    async card_count(volume_id) {
      const list = cardPhotos.get(volume_id) ?? [];
      return { photos: list.length, total_bytes: list.reduce((s, p) => s + p.size_bytes, 0), samples: list.slice(0, 6).map((p) => p.rel_path) };
    },
    async card_scan(volume_id) {
      const vol = volumes.find((v) => v.volume.id === volume_id);
      if (!vol || !vol.online) throw new ApiError('the card is not available', 'drive_missing');
      const list = (cardPhotos.get(volume_id) ?? []).map((p) => ({ ...p }));
      const years = list.map((p) => p.taken_year).filter((y): y is number => y != null);
      const scan: CardScan = {
        volume_id, volume_name: vol.volume.worker_name ?? vol.volume.label, photos: list, videos_skipped: 0, unreadable: [],
        first_year: years.length ? Math.min(...years) : null, last_year: years.length ? Math.max(...years) : null,
        total_bytes: list.reduce((s, p) => s + p.size_bytes, 0),
      };
      return scan;
    },
    async plan_ingest(volume_id, selected, album_id, destination_volume_id = null, destination_folder = null) {
      return computePlan(volume_id, selected, album_id, destination_volume_id, destination_folder).plan;
    },
    async start_ingest(volume_id, selected, album_id, keep_duplicates, destination_volume_id = null, destination_folder = null) {
      const { plan, planned } = computePlan(volume_id, selected, album_id, destination_volume_id, destination_folder);
      if (plan.selected_count === 0) throw new ApiError('no photos chosen', 'invalid_input');
      if (plan.issues.length > 0) throw new ApiError(plan.issues[0].message, plan.issues[0].code);
      const id = `mock-job-${nextJobId++}`;
      const keep = new Set(keep_duplicates);
      const conflictSet = new Set(plan.conflicts.map((c) => c.rel_path));
      const plannedBy = new Map(planned.map((p) => [p.rel_path, p]));
      const items: JobItem[] = [];
      let seq = 0;
      for (const p of planned) {
        const isConflict = conflictSet.has(p.rel_path);
        const skipped = isConflict && !keep.has(p.rel_path);
        items.push({
          id: seq + 1, job_id: id, seq, op: 'copy', source_volume_id: volume_id, source_path: p.rel_path,
          dest_volume_id: skipped ? null : p.dest_volume_id,
          dest_path: skipped ? null : p.dest_rel_path,
          size_bytes: p.photo.size_bytes, hash: null, temp_path: null,
          state: skipped ? 'skipped' : 'pending', decision: isConflict ? (skipped ? 'duplicate' : 'keep') : null,
          error_code: null, photo_id: null,
        });
        seq++;
      }
      const job: Job = { id, kind: 'ingest', state: 'running', source_volume_id: volume_id, album_id, created_at: nowIso(), updated_at: nowIso(), finished_at: null, undone_by_job_id: null };
      const view: JobView = { job, items, album_name: albumById(album_id)?.name ?? null, source_volume_name: volumes.find((v) => v.volume.id === volume_id)?.volume.label ?? null };
      jobs.unshift(view);
      return { ...job };
    },
    async task_progress() {
      return [0, 0];
    },
    async task_stop() {},
    async has_bin(volume_id) {
      return volume_id !== 'fake:card';
    },
    async delete_overview(volume_id) {
      const card = (cardPhotos.get(volume_id) ?? []).length > 0;
      return { has_bin: !card, saved: (cardPhotos.get(volume_id) ?? []).filter((_, i) => i % 3 === 0).map((p) => p.rel_path) };
    },
    async delete_files(_volume_id, rel_paths) {
      return { removed: rel_paths, kept: [] };
    },
    async restore_deleted(_volume_id, rel_paths) {
      return rel_paths;
    },
    async show_in_folder() {},
    async pictures_folder() {
      return ['fake:A', 'Pictures'] as [string, string];
    },
    async unfinished_job() {
      return null;
    },
    async abandon_job() {},
    async run_job(job_id): Promise<RunOutcome> {
      const view = jobs.find((j) => j.job.id === job_id);
      if (!view) throw new ApiError('job not found', 'not_found');
      const sourceVol = volumes.find((v) => v.volume.id === view.job.source_volume_id);
      if (!sourceVol || !sourceVol.online) {
        view.job.state = 'paused_card';
        view.job.updated_at = nowIso();
        const outcome: RunOutcome = { job: { ...view.job }, state: 'paused_card', done: view.items.filter((i) => i.state === 'done').length, skipped: view.items.filter((i) => i.state === 'skipped').length, failed: 0, failed_files: [], remaining: view.items.filter((i) => i.state === 'pending').length, missing_volume: view.job.source_volume_id, error: null };
        return outcome;
      }
      const albumId = view.job.album_id;
      const pendingCount = view.items.filter((i) => i.state === 'pending').length;
      // Instead of one long sleep, process the batch in a few visible steps so
      // the "12 van 240 klaar" progress in the mock behaves like the real app.
      const stepSize = Math.max(10, Math.ceil(pendingCount / 6));
      let processed = 0;
      for (const item of view.items) {
        if (item.state !== 'pending') continue;
        if (processed > 0 && processed % stepSize === 0) await sleep(120);
        processed++;
        const destVol = volumes.find((v) => v.volume.id === item.dest_volume_id);
        if (!destVol || !destVol.online) {
          view.job.state = 'paused_drive';
          const outcome: RunOutcome = { job: { ...view.job }, state: 'paused_drive', done: view.items.filter((i) => i.state === 'done').length, skipped: view.items.filter((i) => i.state === 'skipped').length, failed: 0, failed_files: [], remaining: view.items.filter((i) => i.state === 'pending').length, missing_volume: item.dest_volume_id, error: null };
          return outcome;
        }
        const card = (cardPhotos.get(item.source_volume_id!) ?? []).find((p) => p.rel_path === item.source_path);
        if (!card) { item.state = 'failed'; item.error_code = 'source_missing'; continue; }
        const destDir = item.dest_path!.split('/').slice(0, -1).join('/');
        const filename = item.dest_path!.split('/').pop()!;
        // never overwrite on collision
        let finalName = filename;
        let n = 2;
        while (photos.some((p) => p.photo.volume_id === destVol.volume.id && p.photo.rel_path.toLowerCase() === `${destDir}/${finalName}`.toLowerCase())) {
          const dot = filename.lastIndexOf('.');
          finalName = dot > 0 ? `${filename.slice(0, dot)} (${n})${filename.slice(dot)}` : `${filename} (${n})`;
          n++;
        }
        const finalRel = `${destDir}/${finalName}`;
        const id = ++photoCounter;
        const newPhoto: Photo = {
          id, volume_id: destVol.volume.id, rel_path: finalRel, filename: finalName, ext: card.ext, size_bytes: card.size_bytes,
          mtime_ns: 0, taken_local: card.taken_local, taken_year: card.taken_year, taken_month: card.taken_month,
          date_source: card.date_source, partial_hash: card.partial_hash, content_hash: `mockfull-${id}`, gps_lat: card.gps_lat, gps_lon: card.gps_lon,
          thumb_state: 'ready', missing: false, album_ids: albumId != null ? [albumId] : [], first_seen_at: nowIso(), last_seen_at: nowIso(),
        };
        photos.push({ photo: newPhoto, volume_name: destVol.volume.worker_name ?? destVol.volume.label, volume_online: true, album_names: albumId != null ? [albumById(albumId)?.name ?? ''] : [], preview_cached: true });
        imageData.set(id, cardData.get(`${item.source_volume_id}|${item.source_path}`) ?? placeholderPhoto({ label: finalName, color: mediaColor(id) }));
        item.state = 'done';
        item.photo_id = id;
        item.hash = `mockfull-${id}`;
        item.dest_path = finalRel;
        item.temp_path = null;
      }
      refreshAlbumCounts();
      const done = view.items.filter((i) => i.state === 'done').length;
      const skipped = view.items.filter((i) => i.state === 'skipped').length;
      const failed = view.items.filter((i) => i.state === 'failed').length;
      view.job.state = 'done';
      view.job.finished_at = nowIso();
      view.job.updated_at = nowIso();
      addEvent('ingest_done', job_id, { job_id, copied: done, skipped, failed });
      logLine('INFO', `job ${job_id}: state=done done=${done} skipped=${skipped} failed=${failed}`);
      return { job: { ...view.job }, state: 'done', done, skipped, failed, failed_files: [], remaining: 0, missing_volume: null, error: null };
    },
    async job_view(job_id) {
      const view = jobs.find((j) => j.job.id === job_id);
      if (!view) throw new ApiError('job not found', 'not_found');
      return { job: { ...view.job }, items: view.items.map((i) => ({ ...i })), album_name: view.album_name, source_volume_name: view.source_volume_name };
    },
    async job_progress(job_id) {
      const view = jobs.find((j) => j.job.id === job_id);
      if (!view) throw new ApiError('job not found', 'not_found');
      const count = (s: string) => view.items.filter((i) => i.state === s).length;
      return { total: view.items.length, done: count('done'), skipped: count('skipped'), failed: count('failed') };
    },
    async undo_job(job_id): Promise<UndoReport> {
      const view = jobs.find((j) => j.job.id === job_id);
      if (!view) throw new ApiError('job not found', 'not_found');
      if (view.job.state !== 'done') throw new ApiError('only a finished job can be undone', 'invalid_input');
      let removed = 0;
      for (const item of view.items) {
        if (item.state !== 'done') continue;
        const idx = item.photo_id != null ? photos.findIndex((p) => p.photo.id === item.photo_id) : -1;
        if (idx >= 0) { photos.splice(idx, 1); imageData.delete(item.photo_id!); removed++; }
        item.state = 'undone';
      }
      refreshAlbumCounts();
      view.job.state = 'undone';
      view.job.undone_by_job_id = `mock-undo-${nextJobId++}`;
      view.job.updated_at = nowIso();
      addEvent('undo_done', job_id, { job_id, removed, skipped_changed: 0, skipped_missing: 0 });
      logLine('INFO', `job ${job_id} undone: removed=${removed}`);
      return { job_id, removed, skipped_changed: 0, skipped_missing: 0, dirs_pruned: 0 };
    },
    async recent_jobs(limit = 20) {
      return jobs.slice(0, limit).map((j) => ({ ...j.job }));
    },
    async eject_volume(volume_id) {
      const vol = volumes.find((v) => v.volume.id === volume_id);
      if (!vol || !vol.online) throw new ApiError('the drive is not connected', 'drive_missing');
      vol.online = false;
      vol.volume.connected = false;
      addEvent('ejected', null, { volume_id });
      logLine('INFO', `volume safely ejected: ${volume_id}`);
    },
    async settings() { return { ...settings }; },
    async save_settings(s) {
      Object.assign(settings, s, { slideshow_seconds: Math.min(10, Math.max(3, s.slideshow_seconds)) });
      settings.index_volumes = [...(s.index_volumes ?? [])];
      settings.index_roots_by_volume = { ...(s.index_roots_by_volume ?? {}) };
      settings.ingest_volume_id = s.ingest_volume_id ?? null;
      addEvent('settings_saved', null, {});
      return { ...settings, index_roots_by_volume: { ...settings.index_roots_by_volume } };
    },
    async pin_is_set() { return pin !== null; },
    async verify_pin(p) {
      if (pin === null) throw new ApiError('PIN is not set', 'pin_not_set');
      if (p !== pin) throw new ApiError('wrong PIN', 'wrong_pin');
    },
    async set_pin(current, new_pin) {
      if (!/^\d{4,8}$/.test(new_pin)) throw new ApiError('PIN must be 4 to 8 digits', 'invalid_input');
      if (pin !== null && current !== pin) throw new ApiError('wrong PIN', 'wrong_pin');
      pin = new_pin;
    },
    async events(limit = 50) { return events.slice(0, limit).map((e) => ({ ...e })); },
    async add_note_event(event_type, payload) { addEvent(event_type, null, { raw: payload }); },
    async propose_plan_from_inventory(inventory_json, slots) {
      const inv = JSON.parse(inventory_json) as { years?: { year: string; gb: number }[]; drives?: { letter: string; label?: string; sizeGB: number; freeGB: number; photoGB: number }[] };
      const years: YearSize[] = (inv.years ?? []).map((y) => ({
        year_key: y.year === 'unknown' ? 'unknown' : String(Number(y.year)),
        year: y.year === 'unknown' ? null : Number(y.year),
        bytes: Math.round(y.gb * GIB),
      }));
      const caps: DriveCapacity[] = [];
      for (const [slot, letter] of slots) {
        const d = (inv.drives ?? []).find((x) => x.letter.replace(':', '').toUpperCase() === letter.replace(':', '').toUpperCase());
        if (!d) continue;
        const cap = Math.round(d.sizeGB * GIB), free = Math.round(d.freeGB * GIB), ph = Math.round(d.photoGB * GIB);
        caps.push({ drive_key: slot, display_name: `Schijf ${slot}`, capacity_bytes: cap, free_bytes: free, non_photo_bytes: Math.max(0, cap - free - ph) });
      }
      return mockPlan(years, caps);
    },
    async propose_plan(years, drives) { return mockPlan(years, drives); },
    async save_plan_proposal(proposal) {
      const id = nextPlanId++;
      planEntries.set(id, proposal.entries);
      const plan: Plan = { id, created_at: nowIso(), approved_at: null, status: 'draft', active: false };
      return plan;
    },
    async approve_plan(plan_id, bindings) {
      const entries = planEntries.get(plan_id) ?? activePlan?.years ?? [];
      for (const [key, volume_id, label] of bindings) {
        const d = drives.find((x) => x.key === key);
        if (d) { d.volume_id = volume_id; d.physical_label = label; }
      }
      activePlan = {
        plan: { id: plan_id, created_at: nowIso(), approved_at: nowIso(), status: 'approved', active: true },
        years: entries,
      };
      addEvent('plan_approved', null, { plan_id });
    },
    async update_drive(key, display_name, active) {
      const d = drives.find((x) => x.key === key);
      if (d) { d.display_name = display_name.trim(); d.active = active; }
    },
    async bind_drive(key, volume_id, physical_label) {
      const d = drives.find((x) => x.key === key);
      if (d) { d.volume_id = volume_id; d.physical_label = physical_label; }
    },
    async photo_image(photo_id, tier) {
      if (options.has('slow')) await new Promise((r) => setTimeout(r, 700));
      const item = photos.find((p) => p.photo.id === photo_id);
      if (!item) throw new ApiError('photo not found', 'not_found');
      // Videos: only the original is a real (tiny) MP4; thumbnails stay placeholders.
      const data = isVideoExt(item.photo.ext)
        ? (tier === 'original' ? DEMO_VIDEO_DATA_URL : placeholderPhoto({ label: item.photo.filename, color: mediaColor(photo_id) }))
        : imageData.get(photo_id) ?? placeholderPhoto({ label: item.photo.filename, color: mediaColor(photo_id) });
      if (tier === 'original' && !item.volume_online) {
        throw new ApiError(`Connect ${item.volume_name} for the full photo.`, 'drive_missing');
      }
      if (tier !== 'original' && !item.volume_online && !item.preview_cached) {
        throw new ApiError(`Connect ${item.volume_name}.`, 'drive_missing');
      }
      return data;
    },
    async card_photo(volume_id, rel_path) {
      return cardData.get(`${volume_id}|${rel_path}`) ?? placeholderPhoto({ label: rel_path.split('/').pop() ?? 'foto' });
    },
    async card_thumb(volume_id, rel_path) {
      if (options.has('slow')) await new Promise((r) => setTimeout(r, 700));
      return cardData.get(`${volume_id}|${rel_path}`) ?? placeholderPhoto({ label: rel_path.split('/').pop() ?? 'foto', w: 640, h: 480 });
    },
    async quick_thumb() {
      // `?slow`: drives that take their time, to see what that looks like.
      if (options.has('slow')) await new Promise((r) => setTimeout(r, 150));
      return null;
    },
    async prepare_thumbs() {},
    async ask_question(text, context = null) {
      const clean = text.trim();
      if (!clean) throw new ApiError('question is empty', 'invalid_input');
      const q: Question = { id: nextQuestionId++, text: clean, context, created_at: nowIso(), resolved_at: null, answer: null };
      questions.unshift(q);
      addEvent('question_asked', null, { id: q.id, context });
      logLine('INFO', `question #${q.id} saved (context ${JSON.stringify(context)})`);
      return { ...q };
    },
    async questions(include_resolved = false) {
      return questions.filter((q) => include_resolved || !q.resolved_at).map((q) => ({ ...q }));
    },
    async resolve_question(id, answer = null) {
      const q = questions.find((x) => x.id === id);
      if (!q) throw new ApiError('question not found', 'not_found');
      q.resolved_at = nowIso();
      if (answer) q.answer = answer;
      addEvent('question_resolved', null, { id });
      logLine('INFO', `question #${id} resolved`);
    },
    async log_tail(lines = 200) {
      return logLines.slice(-Math.max(1, lines)).join('\n');
    },
    async log_path() {
      return '%LOCALAPPDATA%\\Kiekbuddy\\logs\\kiekbuddy.log';
    },
    async set_autostart(enabled) {
      logLine('INFO', `setting autostart: ${enabled}`);
    },
    async open_external(url) {
      if (url.startsWith('mailto:')) {
        window.location.href = url;
        return;
      }
      window.open(url, '_blank', 'noopener');
    },
    async open_photo_external(photo_id) {
      const item = photos.find((p) => p.photo.id === photo_id);
      if (!item) throw new ApiError('photo not found', 'not_found');
      if (!item.volume_online) throw new ApiError(`Connect ${item.volume_name}.`, 'drive_missing');
      logLine('INFO', `open original externally: ${item.photo.filename}`);
    },
    async app_version() {
      return __APP_VERSION__;
    },
    async check_update() {
      if (!mockUpdateVersion) return null;
      return {
        version: mockUpdateVersion,
        current_version: __APP_VERSION__,
        notes: 'Small improvements and bug fixes.',
        date: nowIso(),
        installable: true,
      };
    },
    async install_update() {
      await new Promise((resolve) => setTimeout(resolve, 900));
    },
  };

  function mockPlan(years: YearSize[], drivesIn: DriveCapacity[]): PlanProposal {
    const caps = [...drivesIn].sort((a, b) => a.drive_key.localeCompare(b.drive_key));
    const usable = caps.map((d) => {
      const nonPhoto = d.non_photo_bytes > 0 || d.free_bytes === 0 ? d.non_photo_bytes : d.capacity_bytes - d.free_bytes;
      return Math.max(0, d.capacity_bytes - Math.max(Math.floor(d.capacity_bytes * 0.1), 20 * GIB) - nonPhoto);
    });
    const remaining = [...usable];
    const known = years.filter((y) => y.year != null).sort((a, b) => (a.year! - b.year!));
    const hasUnknown = years.some((y) => y.year == null);
    const unknownBytes = years.filter((y) => y.year == null).reduce((s, y) => s + y.bytes, 0);
    const entries: PlanYear[] = [];
    const overflow: string[] = [];
    let di = 0;
    for (const y of known) {
      let idx = di;
      while (idx < caps.length && y.bytes > remaining[idx]) idx++;
      if (idx >= caps.length) { overflow.push(y.year_key); continue; }
      di = idx; remaining[idx] -= y.bytes;
      entries.push({ year_key: y.year_key, year: y.year, drive_key: caps[idx].drive_key, est_bytes: y.bytes });
    }
    let unknownIdx = 0;
    remaining.forEach((r, i) => { if (r >= remaining[unknownIdx]) unknownIdx = i; });
    if (hasUnknown) {
      if (unknownBytes <= remaining[unknownIdx]) remaining[unknownIdx] -= unknownBytes; else overflow.push('unknown');
      entries.push({ year_key: 'unknown', year: null, drive_key: caps[unknownIdx].drive_key, est_bytes: unknownBytes });
    }
    entries.sort((a, b) => (a.year ?? 9999) - (b.year ?? 9999));
    const labels: [string, string][] = caps.map((c) => {
      const ys = entries.filter((e) => e.drive_key === c.drive_key && e.year != null).map((e) => e.year!).sort((a, b) => a - b);
      if (!ys.length) return [c.drive_key, `${c.drive_key} · geen jaren`];
      if (ys.length === 1) return [c.drive_key, `${c.drive_key} · ${ys[0]}`];
      return [c.drive_key, `${c.drive_key} · ${ys[0]}–${ys[ys.length - 1]}`];
    });
    return {
      entries, unknown_drive_key: caps[unknownIdx]?.drive_key ?? '', overflow_years: overflow,
      warnings: overflow.length ? [`Deze jaren passen niet binnen het plan: ${overflow.join(', ')}. Maak ruimte of pas het plan aan.`] : [],
      labels,
    };
  }

  // Expose for manual testing in the console.
  const state: MockState = {
    volumes, photos, albums, drives, get activePlan() { return activePlan; }, set activePlan(v) { activePlan = v; },
    planEntries, events, jobs, settings, get pin() { return pin; }, set pin(v) { pin = v; },
    nextPhotoId: photoCounter, nextAlbumId, nextJobId, nextEventId, nextPlanId, cardPhotos, cardData, imageData, nextDriveSeq: 0,
  };
  void state;
  void (backend as unknown as { __state?: MockState }).__state;
  (backend as unknown as { __state?: MockState }).__state = state;
  return backend;
}
