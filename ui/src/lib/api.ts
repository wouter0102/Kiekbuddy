// Backend selection: real Tauri invoke inside the desktop shell, in-browser
// mock for design review and Linux development (`npm run dev`).
import { ApiError } from './types';
import type { Backend, PhotoFilter, Settings, YearSize, DriveCapacity } from './types';

function errFrom(e: unknown): ApiError {
  if (e && typeof e === 'object') {
    const o = e as Record<string, unknown>;
    if (typeof o.message === 'string') {
      return new ApiError(o.message, typeof o.code === 'string' ? o.code : 'error');
    }
  }
  return new ApiError(String(e));
}

export function isTauri(): boolean {
  return typeof window !== 'undefined' && ('__TAURI_INTERNALS__' in window || '__TAURI__' in window);
}

export async function getBackend(): Promise<Backend> {
  if (isTauri()) {
    const { invoke } = await import('@tauri-apps/api/core');
    const call = async <T>(cmd: string, args?: Record<string, unknown>): Promise<T> => {
      try {
        return await invoke<T>(cmd, args ?? {});
      } catch (e) {
        throw errFrom(e);
      }
    };
    return {
      app_overview: () => call('app_overview'),
      refresh_volumes: () => call('refresh_volumes'),
      library: (filter: PhotoFilter) => call('library', { filter }),
      library_by_ids: (ids: number[]) => call('library_by_ids', { ids }),
      viewer_context: (filter: PhotoFilter, limit = 2000, around: number | null = null) => call('viewer_context', { filter, limit, around }),
      folder_drives: () => call('folder_drives'),
      folder_listing: (volume_id: string, rel_path: string | null = null) =>
        call('folder_listing', { volume_id, rel_path }),
      albums: () => call('albums'),
      create_album: (name: string, origin = 'client') => call('create_album', { name, origin }),
      find_similar_album: (name: string) => call('find_similar_album', { name }),
      scan_volume: (volume_id: string) => call('scan_volume', { volume_id }),
      photo_folders: (volume_id: string) => call('photo_folders', { volume_id }),
      browse_folders: (volume_id: string, rel_path: string | null = null) =>
        call('browse_folders', { volume_id, rel_path }),
      card_scan: (volume_id: string) => call('card_scan', { volume_id }),
      card_count: (volume_id: string) => call('card_count', { volume_id }),
      hold_scan: (on: boolean) => call('hold_scan', { on }),
      cleanup_scan: (volume_id: string) => call('cleanup_scan', { volume_id }),
      cleanup_verify: (volume_id: string, rel_paths: string[]) => call('cleanup_verify', { volume_id, rel_paths }),
      cleanup_remove: (volume_id: string, rel_paths: string[]) => call('cleanup_remove', { volume_id, rel_paths }),
      duplicates_scan: (volume_id: string) => call('duplicates_scan', { volume_id }),
      duplicates_remove: (volume_id: string, keep_rel: string, remove_rels: string[], permanent: boolean) => call('duplicates_remove', { volume_id, keep_rel, remove_rels, permanent }),
      duplicates_rename: (volume_id: string, rel_path: string, new_name: string, group: string[]) => call('duplicates_rename', { volume_id, rel_path, new_name, group }),
      plan_ingest: (volume_id: string, selected: string[] | null, album_id: number | null, destination_volume_id: string | null = null, destination_folder: string | null = null) =>
        call('plan_ingest', { volume_id, selected, album_id, destination_volume_id, destination_folder }),
      start_ingest: (volume_id: string, selected: string[] | null, album_id: number | null, keep_duplicates: string[], destination_volume_id: string | null = null, destination_folder: string | null = null) =>
        call('start_ingest', { volume_id, selected, album_id, keep_duplicates, destination_volume_id, destination_folder }),
      run_job: (job_id: string) => call('run_job', { job_id }),
      unfinished_job: () => call('unfinished_job'),
      show_in_folder: (photo_id: number) => call('show_in_folder', { photo_id }),
      pictures_folder: () => call('pictures_folder'),
      task_progress: () => call('task_progress'),
      task_stop: () => call('task_stop'),
      has_bin: (volume_id: string) => call('has_bin', { volume_id }),
      delete_overview: (volume_id: string) => call('delete_overview', { volume_id }),
      delete_files: (volume_id: string, rel_paths: string[], permanent: boolean) => call('delete_files', { volume_id, rel_paths, permanent }),
      restore_deleted: (volume_id: string, rel_paths: string[]) => call('restore_deleted', { volume_id, rel_paths }),
      abandon_job: (job_id: string) => call('abandon_job', { job_id }),
      job_view: (job_id: string) => call('job_view', { job_id }),
      job_progress: (job_id: string) => call('job_progress', { job_id }),
      undo_job: (job_id: string) => call('undo_job', { job_id }),
      recent_jobs: (limit = 20) => call('recent_jobs', { limit }),
      eject_volume: (volume_id: string) => call('eject_volume', { volume_id }),
      settings: () => call('settings'),
      save_settings: (settings: Settings) => call('save_settings', { settings }),
      pin_is_set: () => call('pin_is_set'),
      verify_pin: (pin: string) => call('verify_pin', { pin }),
      set_pin: (current: string | null, new_pin: string) => call('set_pin', { current, new_pin }),
      events: (limit = 50) => call('events', { limit }),
      add_note_event: (event_type: string, payload: string) => call('add_note_event', { event_type, payload }),
      propose_plan_from_inventory: (inventory_json: string, slots: [string, string][]) =>
        call('propose_plan_from_inventory', {
          inventory_json,
          slots: slots.map(([drive_key, letter]) => ({ drive_key, letter })),
        }),
      propose_plan: (years: YearSize[], drives: DriveCapacity[]) => call('propose_plan', { years, drives }),
      save_plan_proposal: (proposal) => call('save_plan_proposal', { proposal }),
      approve_plan: (plan_id: number, bindings: [string, string | null, string | null][]) =>
        call('approve_plan', { plan_id, bindings }),
      update_drive: (key: string, display_name: string, active: boolean) =>
        call('update_drive', { key, display_name, active }),
      bind_drive: (key: string, volume_id: string | null, physical_label: string | null) =>
        call('bind_drive', { key, volume_id, physical_label }),
      photo_image: (photo_id: number, tier: 'thumb' | 'preview' | 'original') =>
        call('photo_image', { photo_id, tier }),
      card_photo: (volume_id: string, rel_path: string) => call('card_photo', { volume_id, rel_path }),
      card_thumb: (volume_id: string, rel_path: string) => call('card_thumb', { volume_id, rel_path }),
      quick_thumb: (src) =>
        call('quick_thumb', 'photoId' in src ? { photo_id: src.photoId } : { volume_id: src.volumeId, rel_path: src.relPath }),
      prepare_thumbs: () => call('prepare_thumbs'),
      ask_question: (text: string, context: string | null = null) => call('ask_question', { text, context }),
      questions: (include_resolved = false) => call('questions', { include_resolved }),
      resolve_question: (id: number, answer: string | null = null) => call('resolve_question', { id, answer }),
      log_tail: (lines = 200) => call('log_tail', { lines }),
      log_path: () => call('log_path'),
      set_autostart: (enabled: boolean) => call('set_autostart', { enabled }),
      open_external: (url: string) => call('open_external', { url }),
      open_photo_external: (photo_id: number) => call('open_photo_external', { photo_id }),
      app_version: () => call('app_version'),
      check_update: () => call('check_update'),
      install_update: () => call('install_update'),
    };
  }
  const { createMockBackend } = await import('./mock');
  return createMockBackend();
}
