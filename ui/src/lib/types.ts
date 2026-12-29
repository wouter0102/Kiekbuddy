// Types mirroring the Rust DTOs (serde snake_case).

export interface Volume {
  id: string;
  serial: string | null;
  label: string;
  worker_name: string | null;
  fs: string | null;
  capacity_bytes: number;
  free_bytes: number;
  connected: boolean;
  last_letter: string | null;
  last_seen_at: string | null;
  is_removable: boolean;
}

export interface Photo {
  id: number;
  volume_id: string;
  rel_path: string;
  filename: string;
  ext: string;
  size_bytes: number;
  mtime_ns: number;
  taken_local: string | null;
  taken_year: number | null;
  taken_month: number | null;
  date_source: string;
  partial_hash: string | null;
  content_hash: string | null;
  gps_lat: number | null;
  gps_lon: number | null;
  thumb_state: string;
  missing: boolean;
  album_ids: number[];
  first_seen_at: string;
  last_seen_at: string;
}

export interface LibraryItem {
  photo: Photo;
  volume_name: string;
  volume_online: boolean;
  album_names: string[];
  preview_cached: boolean;
}

export interface Album {
  id: number;
  name: string;
  origin: string;
  created_at: string;
  photo_count: number;
}

export interface ConnectedVolume {
  volume: Volume;
  online: boolean;
  looks_like_card: boolean;
}

export interface CardPhoto {
  rel_path: string;
  filename: string;
  ext: string;
  size_bytes: number;
  taken_local: string | null;
  taken_year: number | null;
  taken_month: number | null;
  date_source: string;
  partial_hash: string | null;
  gps_lat: number | null;
  gps_lon: number | null;
  is_video: boolean;
}

export interface CardCount {
  photos: number;
  total_bytes: number;
  samples: string[];
}

export interface CardScan {
  volume_id: string;
  volume_name: string;
  photos: CardPhoto[];
  videos_skipped: number;
  unreadable: string[];
  first_year: number | null;
  last_year: number | null;
  total_bytes: number;
}

export interface PlanYear {
  year_key: string;
  year: number | null;
  drive_key: string;
  est_bytes: number;
}

export interface Plan {
  id: number;
  created_at: string;
  approved_at: string | null;
  status: string;
  active: boolean;
}

export interface ActivePlan {
  plan: Plan;
  years: PlanYear[];
}

export interface Drive {
  key: string;
  display_name: string;
  volume_id: string | null;
  physical_label: string | null;
  active: boolean;
}

export interface PlanProposal {
  entries: PlanYear[];
  unknown_drive_key: string;
  overflow_years: string[];
  warnings: string[];
  labels: [string, string][];
}

export interface YearSize {
  year_key: string;
  year: number | null;
  bytes: number;
}

export interface DriveCapacity {
  drive_key: string;
  display_name: string;
  capacity_bytes: number;
  free_bytes: number;
  non_photo_bytes: number;
}

export interface Settings {
  worker_name: string;
  /** UI language: `"nl"` (default) or `"en"`. */
  language: string;
  worker_email: string;
  slideshow_seconds: number;
  slideshow_loop: boolean;
  viewer_filmstrip: boolean;
  autostart: boolean;
  index_roots: string[];
  inbox_name: string;
  /** Simple setup: volumes ticked for indexing. */
  index_volumes: string[];
  /** Simple setup: per volume the chosen top-level folders (empty = whole drive). */
  index_roots_by_volume: Record<string, string[]>;
  /** Simple setup: drive that receives new photos from cards. */
  destination_volume_id: string | null;
  /** Simple setup: the volume normally used to hand over new photos (by stable id, not letter). */
  ingest_volume_id: string | null;
  folder_structure?: string;
  folder_template?: string;
}

export interface UpdateInfo {
  version: string;
  current_version: string;
  notes: string | null;
  date: string | null;
  /** False for Linux RPM/deb packages (only Windows and Linux AppImage self-update). */
  installable: boolean;
}

export interface FolderInfo {
  rel_path: string;
  photo_count: number;
}

export interface FolderNode {
  name: string;
  /** `/`-separated path relative to the volume root. */
  rel_path: string;
  has_children: boolean;
}

export interface PhotoFilter {
  album_id?: number | null;
  volume_id?: string | null;
  year?: number | null;
  month?: number | null;
  day?: number | null;
  unknown_date?: boolean;
  search?: string | null;
  /** Physical folder path on the volume (`""` = drive root). */
  folder?: string | null;
  /** Only photos stored directly in `folder` (not in subfolders). */
  folder_direct?: boolean;
  limit?: number | null;
  offset?: number | null;
}

export interface FolderDrive {
  volume_id: string;
  name: string;
  photo_count: number;
  online: boolean;
}

export interface LibraryFolder {
  name: string;
  rel_path: string;
  photo_count: number;
  has_children: boolean;
}

export interface FolderListing {
  volume_id: string;
  rel_path: string;
  parent: string | null;
  folders: LibraryFolder[];
  direct_photo_count: number;
  total_photo_count: number;
}

export interface ConflictItem {
  rel_path: string;
  filename: string;
  size_bytes: number;
  existing_photo_id: number;
  existing_rel_path: string;
  existing_album: string | null;
}

export interface PlanIssue {
  rel_path: string;
  filename: string;
  code: string;
  /** English fallback message; the UI localizes from `code` + `detail`. */
  message: string;
  detail?: string | null;
}

export interface PlanFolder {
  path: string;
  photos: number;
  /** Already on the drive; otherwise it will be made. */
  exists: boolean;
}

export interface IngestPlan {
  volume_id: string;
  album: Album | null;
  selected_count: number;
  target_summary: string;
  conflicts: ConflictItem[];
  batch_duplicates: string[];
  issues: PlanIssue[];
  /** Exactly the folders the new photos go into. */
  folders: PlanFolder[];
  can_start: boolean;
}

export interface Job {
  id: string;
  kind: string;
  state: string;
  source_volume_id: string | null;
  album_id: number | null;
  created_at: string;
  updated_at: string;
  finished_at: string | null;
  undone_by_job_id: string | null;
}

export type ItemState = 'pending' | 'copying' | 'verified' | 'done' | 'skipped' | 'failed' | 'undone';

export interface JobItem {
  id: number;
  job_id: string;
  seq: number;
  op: string;
  source_volume_id: string | null;
  source_path: string;
  dest_volume_id: string | null;
  dest_path: string | null;
  size_bytes: number;
  hash: string | null;
  temp_path: string | null;
  state: ItemState;
  decision: string | null;
  error_code: string | null;
  photo_id: number | null;
}

export interface JobProgress {
  total: number;
  done: number;
  skipped: number;
  failed: number;
}

export interface CleanupPhoto {
  photo_id?: number | null;
  rel_path: string;
  filename: string;
  taken_local?: string | null;
  size_bytes: number;
  ext: string;
}

export interface CleanupCheck {
  rel_path: string;
  filename: string;
  ok: boolean;
  reason: string;
}

export interface CleanupReport {
  removed: string[];
  kept: CleanupCheck[];
}

export interface DuplicateCopy {
  rel_path: string;
  filename: string;
  taken_local?: string | null;
  size_bytes: number;
}

export interface DuplicateGroup {
  hash: string;
  copies: DuplicateCopy[];
}

export interface JobView {
  job: Job;
  items: JobItem[];
  album_name: string | null;
  source_volume_name: string | null;
}

export interface RunOutcome {
  failed_files: string[];
  job: Job;
  state: string;
  done: number;
  skipped: number;
  failed: number;
  remaining: number;
  missing_volume: string | null;
  error: string | null;
}

export interface UndoReport {
  job_id: string;
  removed: number;
  skipped_changed: number;
  skipped_missing: number;
  dirs_pruned: number;
}

export interface LibraryOverview {
  total_photos: number;
  album_count: number;
  volumes: ConnectedVolume[];
  active_plan: ActivePlan | null;
  drives: Drive[];
  years: [number, number][];
  /** `[year, month, count]` for months with photos. */
  months: [number, number, number][];
  /** `[year, month, day, count]` for days with photos. */
  days: [number, number, number, number][];
  unknown_date_count: number;
  open_questions: number;
}

export interface Question {
  id: number;
  text: string;
  context: string | null;
  created_at: string;
  resolved_at: string | null;
  answer: string | null;
}

export interface EventItem {
  id: number;
  job_id: string | null;
  event_type: string;
  payload_json: string;
  created_at: string;
}

export interface ScanStats {
  photos_seen: number;
  photos_new: number;
  photos_inserted_or_updated: number;
  photos_unchanged: number;
  missing_marked: number;
  unknown_date: number;
  with_gps: number;
  by_year: Record<string, number>;
  errors: string[];
  skipped_locked_dirs: number;
}

export class ApiError extends Error {
  code: string;
  constructor(message: string, code = 'error') {
    super(message);
    this.name = 'ApiError';
    this.code = code;
  }
}

/** The backend contract: implemented by Tauri invoke and by the browser mock. */
export interface UnfinishedJob {
  job: Job;
  copied: number;
  left: number;
}

export interface Backend {
  app_overview(): Promise<LibraryOverview>;
  refresh_volumes(): Promise<ConnectedVolume[]>;
  library(filter: PhotoFilter): Promise<LibraryItem[]>;
  library_by_ids(ids: number[]): Promise<LibraryItem[]>;
  viewer_context(filter: PhotoFilter, limit?: number, around?: number): Promise<number[]>;
  folder_drives(): Promise<FolderDrive[]>;
  folder_listing(volume_id: string, rel_path?: string | null): Promise<FolderListing>;
  albums(): Promise<Album[]>;
  create_album(name: string, origin?: string): Promise<Album>;
  find_similar_album(name: string): Promise<Album | null>;
  scan_volume(volume_id: string): Promise<ScanStats>;
  photo_folders(volume_id: string): Promise<FolderInfo[]>;
  browse_folders(volume_id: string, rel_path?: string | null): Promise<FolderNode[]>;
  card_scan(volume_id: string): Promise<CardScan>;
  /** What is on it at first sight, before the dates are read. */
  card_count(volume_id: string): Promise<CardCount>;
  /** Pause counting drives in the background. */
  hold_scan(on: boolean): Promise<void>;
  cleanup_scan(volume_id: string): Promise<CleanupPhoto[]>;
  cleanup_verify(volume_id: string, rel_paths: string[]): Promise<CleanupCheck[]>;
  cleanup_remove(volume_id: string, rel_paths: string[]): Promise<CleanupReport>;
  duplicates_scan(volume_id: string): Promise<DuplicateGroup[]>;
  duplicates_remove(volume_id: string, keep_rel: string, remove_rels: string[], permanent: boolean): Promise<CleanupReport>;
  duplicates_rename(volume_id: string, rel_path: string, new_name: string, group: string[]): Promise<string>;
  plan_ingest(volume_id: string, selected: string[] | null, album_id: number | null, destination_volume_id?: string | null, destination_folder?: string | null): Promise<IngestPlan>;
  start_ingest(volume_id: string, selected: string[] | null, album_id: number | null, keep_duplicates: string[], destination_volume_id?: string | null, destination_folder?: string | null): Promise<Job>;
  run_job(job_id: string): Promise<RunOutcome>;
  unfinished_job(): Promise<UnfinishedJob | null>;
  show_in_folder(photo_id: number): Promise<void>;
  pictures_folder(): Promise<[string, string] | null>;
  has_bin(volume_id: string): Promise<boolean>;
  /** Files handled and in total (0 while counting) of the running check. */
  task_progress(): Promise<[number, number]>;
  task_stop(): Promise<void>;
  delete_overview(volume_id: string): Promise<DeleteOverview>;
  delete_files(volume_id: string, rel_paths: string[], permanent: boolean): Promise<DeleteReport>;
  restore_deleted(volume_id: string, rel_paths: string[]): Promise<string[]>;
  abandon_job(job_id: string): Promise<void>;
  job_view(job_id: string): Promise<JobView>;
  job_progress(job_id: string): Promise<JobProgress>;
  undo_job(job_id: string): Promise<UndoReport>;
  recent_jobs(limit?: number): Promise<Job[]>;
  eject_volume(volume_id: string): Promise<void>;
  settings(): Promise<Settings>;
  save_settings(settings: Settings): Promise<Settings>;
  pin_is_set(): Promise<boolean>;
  verify_pin(pin: string): Promise<void>;
  set_pin(current: string | null, new_pin: string): Promise<void>;
  events(limit?: number): Promise<EventItem[]>;
  add_note_event(event_type: string, payload: string): Promise<void>;
  propose_plan_from_inventory(inventory_json: string, slots: [string, string][]): Promise<PlanProposal>;
  propose_plan(years: YearSize[], drives: DriveCapacity[]): Promise<PlanProposal>;
  save_plan_proposal(proposal: PlanProposal): Promise<Plan>;
  approve_plan(plan_id: number, bindings: [string, string | null, string | null][]): Promise<void>;
  update_drive(key: string, display_name: string, active: boolean): Promise<void>;
  bind_drive(key: string, volume_id: string | null, physical_label: string | null): Promise<void>;
  photo_image(photo_id: number, tier: 'thumb' | 'preview' | 'original'): Promise<string>;
  card_photo(volume_id: string, rel_path: string): Promise<string>;
  card_thumb(volume_id: string, rel_path: string): Promise<string>;
  /** A first picture for a tile; `ready` when it is the thumbnail itself. */
  quick_thumb(src: { photoId: number } | { volumeId: string; relPath: string }): Promise<{ data_url: string; ready: boolean } | null>;
  /** Make missing thumbnails in the background. Resolves when done. */
  prepare_thumbs(): Promise<void>;
  ask_question(text: string, context?: string | null): Promise<Question>;
  questions(include_resolved?: boolean): Promise<Question[]>;
  resolve_question(id: number, answer?: string | null): Promise<void>;
  log_tail(lines?: number): Promise<string>;
  log_path(): Promise<string | null>;
  set_autostart(enabled: boolean): Promise<void>;
  open_external(url: string): Promise<void>;
  open_photo_external(photo_id: number): Promise<void>;
  app_version(): Promise<string>;
  check_update(): Promise<UpdateInfo | null>;
  install_update(): Promise<void>;
}

export interface DeleteOverview {
  has_bin: boolean;
  saved: string[];
}
export interface DeleteReport {
  removed: string[];
  kept: CleanupCheck[];
}
/** What the delete dialog needs; the callbacks keep the screen behind it right. */
export interface DeleteRequest {
  volumeId: string;
  items: CleanupPhoto[];
  hasBin: boolean;
  saved: Set<string>;
  onReview?: () => void;
  /** Removes a batch in another way than plain deleting (extra copies). */
  remove?: (relPaths: string[]) => Promise<DeleteReport>;
  /** Says what stays, instead of the text about copies on other drives. */
  keptNote?: string;
  onRemoved: (relPaths: string[]) => void;
  onRestored: (relPaths: string[]) => void;
}
