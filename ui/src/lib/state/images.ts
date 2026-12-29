import type { Backend } from '../types';

const cache = new Map<string, Promise<string>>();

const MAX_CACHED_IMAGES = 400;

function cached(key: string, load: () => Promise<string>): Promise<string> {
  let p = cache.get(key);
  if (p) {
    // Refresh recency: delete + re-insert moves the key to the end (LRU order).
    cache.delete(key);
    cache.set(key, p);
    return p;
  }
  p = load().catch((e) => {
    cache.delete(key);
    throw e;
  });
  cache.set(key, p);
  // Keep memory bounded on big libraries: drop the least recently used entries.
  while (cache.size > MAX_CACHED_IMAGES) {
    const oldest = cache.keys().next().value;
    if (oldest === undefined) break;
    cache.delete(oldest);
  }
  return p;
}

/** Cached 320 px thumbnail (or preview/original) as a data URL. */
export function getPhotoImage(backend: Backend, photoId: number, tier: 'thumb' | 'preview' | 'original' = 'thumb'): Promise<string> {
  return cached(`${tier}:${photoId}`, () => backend.photo_image(photoId, tier));
}

/** Return an already-requested image promise without starting a new load. */
export function peekPhotoImage(photoId: number, tier: 'thumb' | 'preview' | 'original' = 'thumb'): Promise<string> | null {
  const key = `${tier}:${photoId}`;
  const p = cache.get(key);
  if (!p) return null;
  cache.delete(key);
  cache.set(key, p);
  return p;
}

// ---- Thumbnails for tiles ----------------------------------------------------
// A few at a time, in the order they appear. What scrolls out of view before it
// has started is dropped, so the tiles on the screen never wait for the rest.

export type ThumbSource = { photoId: number } | { volumeId: string; relPath: string };

interface Job {
  run: () => Promise<void>;
  dropped: boolean;
}

const AT_ONCE = 4;
const quickJobs: Job[] = [];
const realJobs: Job[] = [];
let working = 0;

function next(): void {
  while (working < AT_ONCE) {
    const job = quickJobs.shift() ?? realJobs.shift();
    if (!job) return;
    if (job.dropped) continue;
    working++;
    void job.run().finally(() => {
      working--;
      next();
    });
  }
}

function loadThumb(backend: Backend, src: ThumbSource, show: (url: string) => void, fail: () => void): () => void {
  const card = 'volumeId' in src;
  const key = card ? `cardthumb:${src.volumeId}:${src.relPath}` : `thumb:${src.photoId}`;
  const job: Job = { dropped: false, run: async () => {} };
  const add = (list: Job[], run: () => Promise<void>) => {
    job.run = run;
    list.push(job);
    next();
  };
  const real = async () => {
    try {
      const url = await cached(key, () =>
        card ? backend.card_thumb(src.volumeId, src.relPath) : backend.photo_image(src.photoId, 'thumb'),
      );
      if (!job.dropped) show(url);
    } catch {
      if (!job.dropped) fail();
    }
  };
  if (cache.has(key)) {
    void real();
  } else {
    // The small picture from the camera first, then the sharp one.
    add(quickJobs, async () => {
      const quick = await backend.quick_thumb(src).catch(() => null);
      if (quick?.ready) void cached(key, async () => quick.data_url);
      if (job.dropped) return;
      if (quick) show(quick.data_url);
      if (!quick?.ready) add(realJobs, real);
    });
  }
  return () => {
    job.dropped = true;
  };
}

/** Keep a tile's picture loaded while it is near the screen. */
export function watchThumb(
  host: HTMLElement,
  backend: Backend,
  src: ThumbSource,
  show: (url: string) => void,
  fail: () => void,
): () => void {
  let stop: (() => void) | null = null;
  let done = false;
  const start = () => {
    stop ??= loadThumb(backend, src, show, () => {
      done = true;
      fail();
    });
  };
  if (!('IntersectionObserver' in window)) {
    start();
    return () => stop?.();
  }
  const io = new IntersectionObserver(
    (entries) => {
      if (entries[entries.length - 1].isIntersecting) start();
      else if (!done) {
        stop?.();
        stop = null;
      }
    },
    { rootMargin: '400px 0px' },
  );
  io.observe(host);
  return () => {
    io.disconnect();
    stop?.();
  };
}

/** Cached original bytes of a card photo (only for a deliberate full-size review). */
export function getCardPhoto(backend: Backend, volumeId: string, relPath: string): Promise<string> {
  return cached(`card:${volumeId}:${relPath}`, () => backend.card_photo(volumeId, relPath));
}

export function clearImageCache(): void {
  cache.clear();
}
