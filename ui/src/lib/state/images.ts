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

/** Cached 320 px thumbnail of a card photo (wizard pick grid — never the full original). */
export function getCardThumb(backend: Backend, volumeId: string, relPath: string): Promise<string> {
  return cached(`cardthumb:${volumeId}:${relPath}`, () => backend.card_thumb(volumeId, relPath));
}

/** Cached original bytes of a card photo (only for a deliberate full-size review). */
export function getCardPhoto(backend: Backend, volumeId: string, relPath: string): Promise<string> {
  return cached(`card:${volumeId}:${relPath}`, () => backend.card_photo(volumeId, relPath));
}

export function clearImageCache(): void {
  cache.clear();
}
