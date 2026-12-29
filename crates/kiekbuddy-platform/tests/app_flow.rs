//! End-to-end test of AppService with fake volumes: index → plan → scan card →
//! duplicates → verified ingest → thumbnails/preview offline → undo → eject → PIN.

use std::fs;
use std::path::Path;

use kiekbuddy_core::db::Store;
use kiekbuddy_core::model::*;
use kiekbuddy_core::planner::{DriveCapacity, YearSize};
use kiekbuddy_core::service::AppService;
use kiekbuddy_core::testutil;
use kiekbuddy_core::CoreError;
use kiekbuddy_platform::{FakePlatform, FakeVolumeSpec};

const GIB: u64 = 1024 * 1024 * 1024;

struct Env {
    _dir: tempfile::TempDir,
    svc: AppService,
    fake: FakePlatform,
    card_dir: std::path::PathBuf,
    drive_a: std::path::PathBuf,
    drive_b: std::path::PathBuf,
}

fn build_env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let card = dir.path().join("card");
    let drive_a = dir.path().join("drive_a");
    let drive_b = dir.path().join("drive_b");
    fs::create_dir_all(card.join("DCIM/100CANON")).unwrap();
    fs::create_dir_all(&drive_a).unwrap();
    fs::create_dir_all(&drive_b).unwrap();

    // --- card contents (real decodable JPEGs with EXIF) ---------------------
    testutil::write_real_exif_jpeg(
        &card.join("DCIM/100CANON/IMG_2024_A.JPG"),
        [200, 60, 60],
        800,
        600,
        Some("2024:07:14 10:00:00"),
        Some((48.8584, 2.2945)),
    );
    testutil::write_real_exif_jpeg(
        &card.join("DCIM/100CANON/IMG_2024_DUP.JPG"),
        [60, 200, 60],
        800,
        600,
        Some("2024:07:15 11:00:00"),
        None,
    );
    testutil::write_real_exif_jpeg(
        &card.join("DCIM/100CANON/IMG_2025.JPG"),
        [60, 60, 200],
        640,
        480,
        Some("2025:01:02 09:30:00"),
        None,
    );
    testutil::write_png(&card.join("DCIM/100CANON/geen_datum.png"), [220, 180, 40]);
    testutil::write_exif_jpeg_full(
        &card.join("DCIM/100CANON/IMG_2023_OUD.JPG"),
        Some("2023:05:05 12:00:00"),
        None,
    );
    // identical copy of IMG_2024_A later on the card → same-batch duplicate
    fs::create_dir_all(card.join("DCIM/extra")).unwrap();
    fs::copy(
        card.join("DCIM/100CANON/IMG_2024_A.JPG"),
        card.join("DCIM/extra/extra_kopie.JPG"),
    )
    .unwrap();

    // --- library already has a copy of IMG_2024_DUP on drive A -------------
    let existing = drive_a.join("Foto's/2024/2024-06/IMG_2024_DUP.JPG");
    fs::create_dir_all(existing.parent().unwrap()).unwrap();
    fs::copy(card.join("DCIM/100CANON/IMG_2024_DUP.JPG"), &existing).unwrap();

    let specs = vec![
        FakeVolumeSpec {
            id: "fake:card".into(),
            root: card.clone(),
            label: "SD-kaart".into(),
            is_removable: true,
            letter: Some("F".into()),
            ..FakeVolumeSpec::new("fake:card", &card, "SD-kaart")
        },
        FakeVolumeSpec {
            id: "fake:A".into(),
            root: drive_a.clone(),
            label: "Foto-HDD 1".into(),
            worker_name: Some("Schijf A".into()),
            is_removable: true,
            letter: Some("D".into()),
            ..FakeVolumeSpec::new("fake:A", &drive_a, "Foto-HDD 1")
        },
        FakeVolumeSpec {
            id: "fake:B".into(),
            root: drive_b.clone(),
            label: "Foto-HDD 2".into(),
            worker_name: Some("Schijf B".into()),
            is_removable: true,
            letter: Some("E".into()),
            ..FakeVolumeSpec::new("fake:B", &drive_b, "Foto-HDD 2")
        },
    ];
    let fake = FakePlatform::new(specs);
    let store = Store::open_in_memory().unwrap();
    let cache_dir = dir.path().join("cache");
    let mut svc = AppService::new(store, fake.handles(), cache_dir);
    svc.refresh_volumes().unwrap();
    Env {
        _dir: dir,
        svc,
        fake,
        card_dir: card,
        drive_a,
        drive_b,
    }
}

fn use_legacy_folder_layout(svc: &kiekbuddy_core::service::AppService) {
    let mut s = svc.settings().unwrap();
    s.folder_structure = "year-month".to_string();
    svc.save_settings(&s).unwrap();
}

fn approve_plan(env: &mut Env) {
    let svc = &env.svc;
    svc.ensure_default_drives().unwrap();
    // Slots: A and B active, C/D inactive.
    svc.update_drive("A", "Schijf A", true).unwrap();
    svc.update_drive("B", "Schijf B", true).unwrap();
    svc.update_drive("C", "Schijf C", false).unwrap();
    svc.update_drive("D", "Schijf D", false).unwrap();
    svc.bind_drive("A", Some("fake:A"), None).unwrap();
    svc.bind_drive("B", Some("fake:B"), None).unwrap();

    let years = vec![
        YearSize {
            year_key: "2024".into(),
            year: Some(2024),
            bytes: 60 * GIB,
        },
        YearSize {
            year_key: "2025".into(),
            year: Some(2025),
            bytes: 30 * GIB,
        },
        YearSize {
            year_key: "unknown".into(),
            year: None,
            bytes: 1 * GIB,
        },
    ];
    let drives = vec![
        DriveCapacity {
            drive_key: "A".into(),
            display_name: "Schijf A".into(),
            capacity_bytes: 100 * GIB,
            free_bytes: 100 * GIB,
            non_photo_bytes: 0,
        },
        DriveCapacity {
            drive_key: "B".into(),
            display_name: "Schijf B".into(),
            capacity_bytes: 100 * GIB,
            free_bytes: 100 * GIB,
            non_photo_bytes: 0,
        },
    ];
    let proposal = svc.propose_plan(&years, &drives);
    assert!(proposal.overflow_years.is_empty());
    // A: 2024 (60) fits (usable 80, remaining 20); 2025 (30) doesn't fit A → B (remaining 50); unknown → B (remaining 49 > 20)
    let d = |y: i32| {
        proposal
            .entries
            .iter()
            .find(|e| e.year == Some(y))
            .unwrap()
            .drive_key
            .clone()
    };
    assert_eq!(d(2024), "A");
    assert_eq!(d(2025), "B");
    let draft = svc.save_plan_proposal(&proposal).unwrap();
    let bindings = vec![
        (
            "A".to_string(),
            Some("fake:A".to_string()),
            Some("A · 2024".to_string()),
        ),
        (
            "B".to_string(),
            Some("fake:B".to_string()),
            Some("B · 2025".to_string()),
        ),
    ];
    svc.approve_plan(draft.id, &bindings).unwrap();
}

#[test]
fn removable_hdd_with_dcim_is_a_normal_drive_once_configured() {
    let mut env = build_env();
    // The fake card volume has a DCIM folder, so initially it looks like a card.
    let before = env.svc.refresh_volumes().unwrap();
    let card = before.iter().find(|v| v.volume.id == "fake:card").unwrap();
    assert!(card.looks_like_card);
    // Used as a destination/library drive, an external (removable) HDD must
    // stop being treated as a camera card.
    let mut settings = env.svc.settings().unwrap();
    settings.destination_volume_id = Some("fake:card".into());
    settings.index_volumes.push("fake:card".into());
    env.svc.save_settings(&settings).unwrap();
    let after = env.svc.refresh_volumes().unwrap();
    let hdd = after.iter().find(|v| v.volume.id == "fake:card").unwrap();
    assert!(
        !hdd.looks_like_card,
        "configured external drive must stay a normal drive"
    );
    // Its photo folders remain usable as a destination.
    let plan = env
        .svc
        .plan_ingest_to("fake:A", None, None, Some("fake:card"))
        .unwrap();
    assert!(plan.can_start || !plan.issues.iter().any(|i| i.code == "drive_missing"));
}

#[test]
fn detached_scan_on_separate_wal_connection_is_visible_to_service() {
    let dir = tempfile::tempdir().unwrap();
    let drive = dir.path().join("drive");
    fs::create_dir_all(drive.join("Foto's/2024/2024-07")).unwrap();
    testutil::write_real_exif_jpeg(
        &drive.join("Foto's/2024/2024-07/IMG_1.JPG"),
        [120, 140, 200],
        800,
        600,
        Some("2024:07:14 10:00:00"),
        None,
    );
    let db_path = dir.path().join("kiekbuddy.db");
    let store = Store::open(&db_path).unwrap();
    let spec = FakeVolumeSpec {
        id: "fake:x".into(),
        worker_name: Some("Schijf X".into()),
        ..FakeVolumeSpec::new("fake:x", &drive, "Schijf X")
    };
    let platform = FakePlatform::new(vec![spec]);
    let cache_dir = dir.path().join("cache");
    let mut svc = AppService::new(store, platform.handles(), cache_dir);
    svc.refresh_volumes().unwrap();

    // The scan uses its own SQLite connection (as the desktop shell does), so
    // the service lock/connection stays free for browsing during a long scan.
    let (root, roots) = svc.scan_inputs("fake:x").unwrap();
    let mut scan_store = Store::open(&db_path).unwrap();
    let stats =
        AppService::scan_volume_detached(&mut scan_store, "fake:x", &root, &roots, &mut |_, _| {})
            .unwrap();
    assert_eq!(stats.photos_seen, 1);
    assert_eq!(stats.missing_marked, 0);

    // The service's long-lived connection sees the committed WAL rows.
    let lib = svc.library(&PhotoFilter::default()).unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].photo.filename, "IMG_1.JPG");
    // Polling after the scan remains healthy and does not rewrite unchanged rows.
    svc.refresh_volumes().unwrap();
    // An in-process scan through the service still works as well.
    let warm = svc.scan_volume("fake:x").unwrap();
    assert_eq!(warm.photos_seen, 1);
    assert_eq!(warm.photos_unchanged, 1);
}

#[test]
fn library_filters_by_specific_day_and_overview_lists_days() {
    let mut env = build_env();
    // Drive A already holds one EXIF-dated photo: 2024-07-15 11:00.
    env.svc.scan_volume("fake:A").unwrap();
    let day = env
        .svc
        .library(&PhotoFilter {
            year: Some(2024),
            month: Some(7),
            day: Some(15),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(day.len(), 1);
    assert_eq!(
        day[0].photo.rel_path,
        "Foto's/2024/2024-06/IMG_2024_DUP.JPG"
    );
    let other_day = env
        .svc
        .library(&PhotoFilter {
            year: Some(2024),
            month: Some(7),
            day: Some(14),
            ..Default::default()
        })
        .unwrap();
    assert!(other_day.is_empty());
    // Viewer context honours the same day filter.
    let ids = env
        .svc
        .viewer_context(
            &PhotoFilter {
                year: Some(2024),
                month: Some(7),
                day: Some(15),
                ..Default::default()
            },
            2000,
        )
        .unwrap();
    assert_eq!(ids.len(), 1);
    let overview = env.svc.overview().unwrap();
    assert!(overview
        .days
        .iter()
        .any(|&(y, m, d, count)| y == 2024 && m == 7 && d == 15 && count == 1));
}

#[test]
fn detached_job_writes_on_its_own_connection_and_progress_is_lightweight() {
    let dir = tempfile::tempdir().unwrap();
    let card = dir.path().join("card");
    let dest = dir.path().join("dest");
    fs::create_dir_all(card.join("DCIM/100CANON")).unwrap();
    fs::create_dir_all(&dest).unwrap();
    testutil::write_real_exif_jpeg(
        &card.join("DCIM/100CANON/IMG_1.JPG"),
        [140, 90, 60],
        800,
        600,
        Some("2025:08:12 12:00:00"),
        None,
    );
    let db_path = dir.path().join("kiekbuddy.db");
    let store = Store::open(&db_path).unwrap();
    let specs = vec![
        FakeVolumeSpec {
            id: "fake:card".into(),
            looks_like_card: Some(true),
            ..FakeVolumeSpec::new("fake:card", &card, "SD-kaart")
        },
        FakeVolumeSpec {
            id: "fake:dest".into(),
            worker_name: Some("Schijf B".into()),
            ..FakeVolumeSpec::new("fake:dest", &dest, "Schijf B")
        },
    ];
    let platform = FakePlatform::new(specs);
    let mut svc = AppService::new(store, platform.handles(), dir.path().join("cache"));
    svc.refresh_volumes().unwrap();
    use_legacy_folder_layout(&svc);
    let job = svc
        .start_ingest_to("fake:card", None, None, Some("fake:dest"), &[])
        .unwrap();

    // A long copy runs on its own WAL connection; the service can still
    // answer progress/library queries while the job writes.
    let copy_store = Store::open(&db_path).unwrap();
    let roots = svc.volume_roots();
    let before = svc.job_progress(&job.id).unwrap();
    assert_eq!(before.total, 1);
    assert_eq!(before.done, 0);
    let out = AppService::run_job_detached(&copy_store, &job.id, &roots).unwrap();
    assert_eq!(out.state, "done");
    assert_eq!(out.done, 1);
    let after = svc.job_progress(&job.id).unwrap();
    assert_eq!((after.total, after.done, after.failed), (1, 1, 0));
    assert_eq!(svc.library(&PhotoFilter::default()).unwrap().len(), 1);
    assert!(dest.join("Foto's/2025/2025-08/IMG_1.JPG").is_file());
}

#[test]
fn wizard_can_choose_destination_per_import_without_settings_default() {
    let env = build_env();
    // No destination in settings and no legacy plan: explicit wizard choice works.
    assert!(env.svc.settings().unwrap().destination_volume_id.is_none());
    let plan = env
        .svc
        .plan_ingest_to("fake:card", None, None, Some("fake:B"))
        .unwrap();
    assert!(plan.can_start, "{:?}", plan.issues);
    assert_eq!(plan.target_summary, "Schijf B");
    assert!(plan.issues.is_empty());

    // A missing destination is reported as a blocking issue, not a crash.
    let bad = env
        .svc
        .plan_ingest_to("fake:card", None, None, Some("fake:nope"))
        .unwrap();
    assert!(!bad.can_start);
    assert!(bad.issues.iter().any(|i| i.code == "drive_missing"));
}

#[test]
fn full_ingest_flow_with_duplicates_conflicts_and_undo() {
    let mut env = build_env();
    use_legacy_folder_layout(&env.svc);
    approve_plan(&mut env);

    // Index existing drive A (one existing photo, copy of the card's IMG_2024_DUP).
    let stats = env.svc.scan_volume("fake:A").unwrap();
    assert_eq!(stats.photos_seen, 1);
    assert_eq!(env.svc.store.count_photos().unwrap(), 1);

    // Scan card (read-only, nothing in the library changes).
    let scan = env.svc.scan_card("fake:card").unwrap();
    assert_eq!(
        scan.photos.len(),
        6,
        "{:?}",
        scan.photos.iter().map(|p| &p.rel_path).collect::<Vec<_>>()
    );
    assert_eq!(scan.first_year, Some(2023));
    assert_eq!(scan.last_year, Some(2025));
    assert_eq!(scan.videos_skipped, 0);
    assert_eq!(env.svc.store.count_photos().unwrap(), 1);

    // Select all except the 2023 photo (not covered by the year plan) and except
    // one copy of the batch duplicate (we keep the "extra" one to see same-batch skip).
    let selected: Vec<String> = scan
        .photos
        .iter()
        .filter(|p| p.rel_path != "DCIM/100CANON/IMG_2023_OUD.JPG")
        .map(|p| p.rel_path.clone())
        .collect();
    assert_eq!(selected.len(), 5);

    let plan = env
        .svc
        .plan_ingest("fake:card", Some(&selected), None)
        .unwrap();
    assert!(plan.issues.is_empty(), "{:?}", plan.issues);
    assert!(plan.can_start);
    assert_eq!(plan.selected_count, 5);
    assert_eq!(plan.conflicts.len(), 1);
    assert_eq!(plan.conflicts[0].filename, "IMG_2024_DUP.JPG");
    assert_eq!(plan.conflicts[0].existing_album, None);
    assert_eq!(plan.batch_duplicates.len(), 1);
    assert!(
        plan.batch_duplicates[0].contains("extra_kopie.JPG")
            || plan.batch_duplicates[0].contains("IMG_2024_A.JPG")
    );
    assert!(plan.target_summary.contains("Schijf A"));
    assert!(plan.target_summary.contains("Schijf B"));

    // Selecting the 2023 photo yields a blocking issue instead of a failure at copy time.
    let plan_bad = env.svc.plan_ingest("fake:card", None, None).unwrap();
    assert!(!plan_bad.can_start);
    assert!(plan_bad.issues.iter().any(|i| i.code == "year_not_in_plan"));

    // Create a new album and start the ingest; the duplicate is skipped by default.
    let album = env
        .svc
        .create_album("Vakantie Frankrijk 2024", "client")
        .unwrap();
    let job = env
        .svc
        .start_ingest("fake:card", Some(&selected), Some(album.id), &[])
        .unwrap();
    let items = env.svc.job_items(&job.id).unwrap();
    assert_eq!(items.len(), 5);
    assert_eq!(
        items
            .iter()
            .filter(|i| i.state == ItemState::Pending)
            .count(),
        3
    );
    assert_eq!(
        items
            .iter()
            .filter(|i| i.state == ItemState::Skipped)
            .count(),
        2
    );

    let out = env.svc.run_job(&job.id).unwrap();
    assert!(
        out.is_finished(),
        "state {} error {:?}",
        out.state,
        out.error
    );
    assert_eq!(
        (out.done, out.skipped, out.failed, out.remaining),
        (3, 2, 0, 0)
    );

    // Files landed on the right drives in the immutable date layout.
    assert!(env
        .drive_a
        .join("Foto's/2024/2024-07/IMG_2024_A.JPG")
        .is_file());
    assert!(env
        .drive_b
        .join("Foto's/2025/2025-01/IMG_2025.JPG")
        .is_file());
    assert!(env
        .drive_b
        .join("Foto's/Onbekende datum/geen_datum.png")
        .is_file());
    assert!(!env
        .drive_a
        .join("Foto's/2024/2024-07/IMG_2024_DUP (2).JPG")
        .exists());
    assert!(!env
        .drive_a
        .join("Foto's/2024/2024-07/extra_kopie.JPG")
        .exists());
    // Source card untouched.
    assert_eq!(
        walkdir::WalkDir::new(&env.card_dir)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .count(),
        6
    );

    // Library now has 4 photos: 1 existing + 3 new; new ones are in the album.
    assert_eq!(env.svc.store.count_photos().unwrap(), 4);
    let lib = env
        .svc
        .library(&PhotoFilter {
            album_id: Some(album.id),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(lib.len(), 3);
    let a = lib
        .iter()
        .find(|i| i.photo.filename == "IMG_2024_A.JPG")
        .unwrap();
    assert_eq!(a.photo.volume_id, "fake:A");
    assert_eq!(a.photo.taken_local.as_deref(), Some("2024-07-14T10:00:00"));
    assert!((a.photo.gps_lat.unwrap() - 48.8584).abs() < 1e-3);
    assert!((a.photo.gps_lon.unwrap() - 2.2945).abs() < 1e-3);
    assert_eq!(a.volume_name, "Schijf A");
    assert!(a.volume_online);
    assert_eq!(a.album_names, vec!["Vakantie Frankrijk 2024".to_string()]);
    assert!(a.photo.content_hash.is_some());

    // Thumbnails + previews are generated from originals, then served from cache offline.
    let (thumb_bytes, mime) = env.svc.image_bytes(a.photo.id, "thumb").unwrap();
    assert_eq!(mime, "image/jpeg");
    let thumb_img = image::load_from_memory(&thumb_bytes).unwrap();
    assert!(thumb_img.width() <= 320 && thumb_img.height() <= 320 && thumb_img.width() > 0);
    let (preview_bytes, _) = env.svc.image_bytes(a.photo.id, "preview").unwrap();
    assert!(image::load_from_memory(&preview_bytes).unwrap().width() >= 320);
    let (orig, orig_mime) = env.svc.image_bytes(a.photo.id, "original").unwrap();
    assert_eq!(orig_mime, "image/jpeg");
    assert_eq!(
        orig,
        fs::read(env.drive_a.join("Foto's/2024/2024-07/IMG_2024_A.JPG")).unwrap()
    );

    // Unplug drive A → photo still visible, preview works from cache, original is unavailable.
    env.fake.unplug("fake:A");
    env.svc.refresh_volumes().unwrap();
    let lib2 = env.svc.library(&PhotoFilter::default()).unwrap();
    let a2 = lib2.iter().find(|i| i.photo.id == a.photo.id).unwrap();
    assert!(!a2.volume_online);
    assert!(a2.preview_cached);
    assert!(env.svc.image_bytes(a.photo.id, "preview").is_ok());
    assert!(matches!(
        env.svc.image_bytes(a.photo.id, "original"),
        Err(CoreError::DriveMissing(_))
    ));
    // Viewing context for the album still lists all three photos.
    let ctx = env
        .svc
        .viewer_context(
            &PhotoFilter {
                album_id: Some(album.id),
                ..Default::default()
            },
            100,
        )
        .unwrap();
    assert_eq!(ctx.len(), 3);

    // Undo removes the created files (drive A needed; plug it back in).
    env.fake.plug(FakeVolumeSpec {
        id: "fake:A".into(),
        root: env.drive_a.clone(),
        label: "Foto-HDD 1".into(),
        worker_name: Some("Schijf A".into()),
        letter: Some("D".into()),
        ..FakeVolumeSpec::new("fake:A", &env.drive_a, "Foto-HDD 1")
    });
    env.svc.refresh_volumes().unwrap();
    let report = env.svc.undo_job(&job.id).unwrap();
    assert_eq!(report.removed, 3, "{:?}", report);
    assert!(!env
        .drive_a
        .join("Foto's/2024/2024-07/IMG_2024_A.JPG")
        .exists());
    assert!(!env
        .drive_b
        .join("Foto's/2025/2025-01/IMG_2025.JPG")
        .exists());
    // The empty month folder created by the job is pruned; the year folder stays
    // because the pre-existing photo in 2024-06 still lives there.
    assert!(!env.drive_a.join("Foto's/2024/2024-07").exists());
    assert!(env
        .drive_a
        .join("Foto's/2024/2024-06/IMG_2024_DUP.JPG")
        .is_file());
    assert!(env.drive_a.join("Foto's").is_dir());
    assert_eq!(env.svc.store.count_photos().unwrap(), 1);
    // Card still has all six files.
    assert_eq!(
        walkdir::WalkDir::new(&env.card_dir)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .count(),
        6
    );
}

#[test]
fn keeping_a_duplicate_copies_it_with_a_collision_name() {
    let mut env = build_env();
    use_legacy_folder_layout(&env.svc);
    approve_plan(&mut env);
    let dup_rel = "DCIM/100CANON/IMG_2024_DUP.JPG".to_string();
    let plan = env
        .svc
        .plan_ingest("fake:card", Some(std::slice::from_ref(&dup_rel)), None)
        .unwrap();
    assert_eq!(plan.conflicts.len(), 0, "index is empty yet → no conflict");
    // No index yet → no conflict: copy succeeds into 2024-07. Now the copy engine indexed it, so a second plan sees the conflict.
    let job = env
        .svc
        .start_ingest("fake:card", Some(std::slice::from_ref(&dup_rel)), None, &[])
        .unwrap();
    let out = env.svc.run_job(&job.id).unwrap();
    assert_eq!(out.done, 1);
    assert!(env
        .drive_a
        .join("Foto's/2024/2024-07/IMG_2024_DUP.JPG")
        .is_file());
    // Re-scan drive A isn't needed: copy engine indexed it. Plan again → conflict.
    let plan2 = env
        .svc
        .plan_ingest("fake:card", Some(std::slice::from_ref(&dup_rel)), None)
        .unwrap();
    assert_eq!(plan2.conflicts.len(), 1);
    // Keep the duplicate → copied under " (2).JPG" without overwriting.
    let job2 = env
        .svc
        .start_ingest(
            "fake:card",
            Some(std::slice::from_ref(&dup_rel)),
            None,
            &[dup_rel.clone()],
        )
        .unwrap();
    let out2 = env.svc.run_job(&job2.id).unwrap();
    assert!(out2.is_finished());
    assert_eq!(out2.done, 1);
    assert!(env
        .drive_a
        .join("Foto's/2024/2024-07/IMG_2024_DUP.JPG")
        .is_file());
    assert!(env
        .drive_a
        .join("Foto's/2024/2024-07/IMG_2024_DUP (2).JPG")
        .is_file());
}

#[test]
fn missing_drive_pauses_and_plan_reports_it() {
    let mut env = build_env();
    approve_plan(&mut env);
    // Unplug drive B: photos from 2025 / unknown cannot be placed.
    env.fake.unplug("fake:B");
    env.svc.refresh_volumes().unwrap();
    let plan = env.svc.plan_ingest("fake:card", None, None).unwrap();
    assert!(plan
        .issues
        .iter()
        .any(|i| i.code == "drive_missing" || i.code == "year_not_in_plan"));
    assert!(!plan.can_start);
    // Only 2024 photos: still placeable on A (the 2023 one is out of plan).
    let only_2024: Vec<String> = env
        .svc
        .scan_card("fake:card")
        .unwrap()
        .photos
        .into_iter()
        .filter(|p| p.taken_year == Some(2024))
        .map(|p| p.rel_path)
        .collect();
    let plan_ok = env
        .svc
        .plan_ingest("fake:card", Some(&only_2024), None)
        .unwrap();
    assert!(plan_ok.issues.is_empty(), "{:?}", plan_ok.issues);
    let job = env
        .svc
        .start_ingest("fake:card", Some(&only_2024), None, &[])
        .unwrap();
    // Drive B disappears between planning and running → pause, then resume after plugging it back.
    env.fake.unplug("fake:A");
    env.svc.refresh_volumes().unwrap();
    let paused = env.svc.run_job(&job.id).unwrap();
    assert!(paused.is_paused());
    assert_eq!(paused.state, job_state::PAUSED_DRIVE);
    assert_eq!(paused.missing_volume.as_deref(), Some("fake:A"));
    env.fake.plug(FakeVolumeSpec {
        id: "fake:A".into(),
        root: env.drive_a.clone(),
        label: "Foto-HDD 1".into(),
        worker_name: Some("Schijf A".into()),
        letter: Some("D".into()),
        ..FakeVolumeSpec::new("fake:A", &env.drive_a, "Foto-HDD 1")
    });
    env.svc.refresh_volumes().unwrap();
    let resumed = env.svc.run_job(&job.id).unwrap();
    assert!(
        resumed.is_finished(),
        "state {} err {:?}",
        resumed.state,
        resumed.error
    );
    assert_eq!(resumed.done, 2);
}

#[test]
fn eject_and_pin() {
    let mut env = build_env();
    // Ejecting the card removes it; the fake ejector recorded it.
    env.svc.eject_volume("fake:card").unwrap();
    assert_eq!(
        env.fake.ejector.ejected.lock().unwrap().as_slice(),
        ["fake:card"]
    );
    let vols = env.svc.refresh_volumes().unwrap();
    assert!(vols
        .iter()
        .all(|v| !(v.volume.id == "fake:card" && v.online)));
    let card_row = vols.iter().find(|v| v.volume.id == "fake:card").unwrap();
    assert!(!card_row.volume.connected);
    assert!(env
        .svc
        .card_photo_bytes("fake:card", "DCIM/100CANON/IMG_2024_A.JPG")
        .is_err());

    // PIN: set, verify, change, lockout.
    assert!(!env.svc.pin_is_set().unwrap());
    env.svc.set_pin(None, "2468").unwrap();
    assert!(env.svc.pin_is_set().unwrap());
    assert!(env.svc.verify_pin("2468").is_ok());
    assert!(matches!(
        env.svc.verify_pin("0000"),
        Err(CoreError::WrongPin)
    ));
    // changing needs the current PIN
    assert!(env.svc.set_pin(Some("0000"), "1357").is_err());
    env.svc.set_pin(Some("2468"), "1357").unwrap();
    assert!(env.svc.verify_pin("1357").is_ok());
    // 5 wrong attempts → locked for 60 s
    for _ in 0..4 {
        assert!(matches!(
            env.svc.verify_pin("9999"),
            Err(CoreError::WrongPin)
        ));
    }
    assert!(matches!(
        env.svc.verify_pin("9999"),
        Err(CoreError::PinLocked(60))
    ));
    assert!(matches!(
        env.svc.verify_pin("1357"),
        Err(CoreError::PinLocked(_))
    ));
    env.fake.clock.advance(60_001);
    assert!(env.svc.verify_pin("1357").is_ok());
}

#[test]
fn inventory_json_feeds_the_planner() {
    let env = build_env();
    let inv = r#"{
      "schemaVersion": 1,
      "totals": { "photos": 4, "gb": 90.0 },
      "drives": [
        { "letter": "D:", "label": "Foto 1", "driveType": "Removable", "sizeGB": 100, "freeGB": 100, "photos": 2, "photoGB": 70, "unknownDate": 0 },
        { "letter": "E:", "label": "Foto 2", "driveType": "Removable", "sizeGB": 100, "freeGB": 100, "photos": 2, "photoGB": 20, "unknownDate": 1 }
      ],
      "years": [
        { "year": "2024", "photos": 1, "gb": 60 },
        { "year": "2025", "photos": 1, "gb": 30 },
        { "year": "unknown", "photos": 1, "gb": 1 }
      ]
    }"#;
    env.svc.ensure_default_drives().unwrap();
    let proposal = env
        .svc
        .propose_plan_from_inventory(inv, &[("A".into(), "D".into()), ("B".into(), "E".into())])
        .unwrap();
    assert!(
        proposal.overflow_years.is_empty(),
        "{:?}",
        proposal.warnings
    );
    let d = |y: i32| {
        proposal
            .entries
            .iter()
            .find(|e| e.year == Some(y))
            .unwrap()
            .drive_key
            .clone()
    };
    assert_eq!(d(2024), "A");
    assert_eq!(d(2025), "B");
    let unk = proposal
        .entries
        .iter()
        .find(|e| e.year_key == "unknown")
        .unwrap();
    assert_eq!(unk.drive_key, "B");
    assert!(
        proposal
            .labels
            .iter()
            .any(|(k, v)| k == "A" && v == "A · 2024"),
        "{:?}",
        proposal.labels
    );
    let _ = Path::new(".");
}

#[test]
fn card_thumbnails_are_downscaled_and_cached() {
    let env = build_env();
    // First call generates the 320 px thumbnail from the card original.
    let first = env
        .svc
        .card_thumbnail_bytes("fake:card", "DCIM/100CANON/IMG_2024_A.JPG", 320)
        .unwrap();
    let img = image::load_from_memory(&first).unwrap();
    assert!(img.width() <= 320 && img.height() <= 320);
    assert_eq!((img.width(), img.height()), (320, 240));
    assert!(
        (first.len() as u64)
            < std::fs::metadata(env.card_dir.join("DCIM/100CANON/IMG_2024_A.JPG"))
                .unwrap()
                .len()
    );
    // Second call is served from the cache and returns identical bytes.
    let second = env
        .svc
        .card_thumbnail_bytes("fake:card", "DCIM/100CANON/IMG_2024_A.JPG", 320)
        .unwrap();
    assert_eq!(first, second);
    let cache_root = env.svc.cache_dir.join("card_upright");
    assert!(walkdir::WalkDir::new(&cache_root)
        .into_iter()
        .filter_map(|e| e.ok())
        .any(|e| e.file_type().is_file()));
    // A missing card is reported as DriveMissing.
    assert!(matches!(
        env.svc.card_thumbnail_bytes("fake:nope", "DCIM/x.JPG", 320),
        Err(CoreError::DriveMissing(_))
    ));
}

#[test]
fn questions_are_captured_for_the_worker() {
    let env = build_env();
    assert!(env.svc.questions(false).unwrap().is_empty());
    let q1 = env
        .svc
        .ask_question("  Hoe maak ik een nieuwe map?  ", Some("hulp"))
        .unwrap();
    let q2 = env
        .svc
        .ask_question(
            "Waar staat mijn foto van de Eiffeltoren?",
            Some("fotoviewer"),
        )
        .unwrap();
    assert_eq!(q1.text, "Hoe maak ik een nieuwe map?");
    let open = env.svc.questions(false).unwrap();
    assert_eq!(open.len(), 2);
    assert_eq!(open[0].id, q2.id);
    env.svc
        .resolve_question(q1.id, Some("Onder Nieuwe map."))
        .unwrap();
    let open = env.svc.questions(false).unwrap();
    assert_eq!(open.len(), 1);
    let all = env.svc.questions(true).unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|q| q.id == q1.id && q.resolved_at.is_some()));
    // The activity log records both events for "Vandaag gedaan".
    let ev = env.svc.events(20).unwrap();
    assert!(ev.iter().any(|e| e.event_type == "question_asked"));
    assert!(ev.iter().any(|e| e.event_type == "question_resolved"));
}

#[test]
fn simple_location_setup_destination_folders_and_card_reader() {
    let mut env = build_env();
    use_legacy_folder_layout(&env.svc);
    env.svc.refresh_volumes().unwrap();
    // No drive plan at all: only "destination = Schijf B" and chosen folders.
    let mut settings = env.svc.settings().unwrap();
    settings.destination_volume_id = Some("fake:B".into());
    settings.index_volumes = vec!["fake:A".into(), "fake:B".into()];
    settings
        .index_roots_by_volume
        .insert("fake:A".into(), vec!["Foto's/2024".into()]);
    env.svc.save_settings(&settings).unwrap();

    // Top-level folders with photos on the card: DCIM (6 photo files incl. the copy).
    let folders = env.svc.photo_folders("fake:card").unwrap();
    assert_eq!(folders.len(), 1, "{folders:?}");
    assert_eq!(folders[0].rel_path, "DCIM");
    assert_eq!(folders[0].photo_count, 6);
    assert!(env.svc.photo_folders("fake:nope").is_err());

    // Folder-limited indexing: only drive A's "Foto's/2024" folder (1 existing photo).
    let stats = env.svc.scan_volume("fake:A").unwrap();
    assert_eq!(stats.photos_seen, 1);

    // Ingest ALL card photos (including the 2023 one) without any drive plan:
    // everything goes to the chosen destination drive B.
    let scan = env.svc.scan_card("fake:card").unwrap();
    assert_eq!(scan.photos.len(), 6);
    let plan = env.svc.plan_ingest("fake:card", None, None).unwrap();
    assert!(plan.issues.is_empty(), "{:?}", plan.issues);
    assert!(plan.can_start);
    assert_eq!(plan.target_summary, "Schijf B");
    let job = env.svc.start_ingest("fake:card", None, None, &[]).unwrap();
    let out = env.svc.run_job(&job.id).unwrap();
    assert!(out.is_finished(), "state {} err {:?}", out.state, out.error);
    // 4 copied; 1 batch duplicate + 1 duplicate of the already-indexed library photo
    // (IMG_2024_DUP.JPG on drive A) are skipped by default.
    assert_eq!((out.done, out.skipped, out.failed), (4, 2, 0));
    assert!(env
        .drive_b
        .join("Foto's/2023/2023-05/IMG_2023_OUD.JPG")
        .is_file());
    assert!(env
        .drive_b
        .join("Foto's/2024/2024-07/IMG_2024_A.JPG")
        .is_file());
    assert!(env
        .drive_b
        .join("Foto's/2025/2025-01/IMG_2025.JPG")
        .is_file());
    assert!(env
        .drive_b
        .join("Foto's/Onbekende datum/geen_datum.png")
        .is_file());

    // If the chosen destination drive is unplugged the plan reports it honestly.
    env.fake.unplug("fake:B");
    env.svc.refresh_volumes().unwrap();
    let plan2 = env
        .svc
        .plan_ingest(
            "fake:card",
            Some(&["DCIM/100CANON/IMG_2024_A.JPG".to_string()]),
            None,
        )
        .unwrap();
    assert!(!plan2.can_start);
    assert!(plan2
        .issues
        .iter()
        .any(|i| i.code == "drive_missing" && i.message.contains("Schijf B")));

    // An assigned ingest volume is treated as a card source even without DCIM.
    settings.ingest_volume_id = Some("fake:reader".into());
    env.svc.save_settings(&settings).unwrap();
    env.fake.plug(FakeVolumeSpec {
        id: "fake:reader".into(),
        root: env.card_dir.clone(),
        label: "Kaartlezer".into(),
        letter: Some("F".into()),
        looks_like_card: Some(false),
        ..FakeVolumeSpec::new("fake:reader", &env.card_dir, "Kaartlezer")
    });
    let vols = env.svc.refresh_volumes().unwrap();
    let reader = vols.iter().find(|v| v.volume.id == "fake:reader").unwrap();
    assert!(
        reader.looks_like_card,
        "assigned ingest volume should force card mode"
    );
    // A second (different) removable volume is a card source as well: the wizard
    // lets the worker choose the source drive per import, so a new drive or a
    // shifted drive letter never matters.
    let plan_other = env.svc.plan_ingest("fake:reader", None, None);
    // The destination drive B is still unplugged here → reported honestly.
    assert!(plan_other.is_err() || !plan_other.unwrap().can_start);
}

#[test]
fn folder_browser_uses_indexed_folders_and_counts() {
    let mut env = build_env();
    // Existing photo on drive A: Foto's/2024/2024-06/IMG_2024_DUP.JPG.
    testutil::write_real_exif_jpeg(
        &env.drive_a.join("root.jpg"),
        [10, 20, 30],
        64,
        48,
        Some("2024:01:02 03:04:05"),
        None,
    );
    fs::create_dir_all(env.drive_a.join("Familie/Verjaardag")).unwrap();
    testutil::write_real_exif_jpeg(
        &env.drive_a.join("Familie/Verjaardag/feest.jpg"),
        [10, 20, 30],
        64,
        48,
        Some("2024:03:04 03:04:05"),
        None,
    );
    testutil::write_real_exif_jpeg(
        &env.drive_a.join("Familie/feest2.jpg"),
        [10, 20, 30],
        64,
        48,
        Some("2024:03:05 03:04:05"),
        None,
    );
    assert_eq!(env.svc.scan_volume("fake:A").unwrap().photos_seen, 4);

    // Drive list only includes drives with indexed photos.
    let drives = env.svc.folder_drives().unwrap();
    assert_eq!(drives.len(), 1);
    assert_eq!(drives[0].volume_id, "fake:A");
    assert_eq!(drives[0].name, "Schijf A");
    assert_eq!(drives[0].photo_count, 4);
    assert!(drives[0].online);

    // Drive root: one direct photo + two top-level folders with recursive counts.
    let top = env.svc.folder_listing("fake:A", None).unwrap();
    assert_eq!(top.rel_path, "");
    assert_eq!(top.parent, None);
    assert_eq!(top.direct_photo_count, 1);
    assert_eq!(top.total_photo_count, 4);
    let names: Vec<(&str, i64)> = top
        .folders
        .iter()
        .map(|f| (f.name.as_str(), f.photo_count))
        .collect();
    assert_eq!(names, vec![("Familie", 2), ("Foto's", 1)]);

    // Folder filter: direct only vs recursive, case-insensitive paths.
    let root_items = env
        .svc
        .library(&PhotoFilter {
            volume_id: Some("fake:A".into()),
            folder: Some(String::new()),
            folder_direct: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(root_items.len(), 1);
    assert_eq!(root_items[0].photo.filename, "root.jpg");

    let fam_direct = env
        .svc
        .library(&PhotoFilter {
            volume_id: Some("fake:A".into()),
            folder: Some("familie".into()),
            folder_direct: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(fam_direct.len(), 1);
    assert_eq!(fam_direct[0].photo.filename, "feest2.jpg");

    let fam_all = env
        .svc
        .library(&PhotoFilter {
            volume_id: Some("fake:A".into()),
            folder: Some("Familie".into()),
            folder_direct: false,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(fam_all.len(), 2);

    // Subfolder level.
    let fam = env.svc.folder_listing("fake:A", Some("Familie")).unwrap();
    assert_eq!(fam.rel_path, "Familie");
    assert_eq!(fam.parent.as_deref(), Some(""));
    assert_eq!(fam.direct_photo_count, 1);
    assert_eq!(fam.total_photo_count, 2);
    assert_eq!(fam.folders.len(), 1);
    assert_eq!(fam.folders[0].name, "Verjaardag");
    assert_eq!(fam.folders[0].rel_path, "Familie/Verjaardag");
    assert_eq!(fam.folders[0].photo_count, 1);
    assert!(fam.folders[0].has_children || fam.folders[0].photo_count == 1);

    // Offline drive keeps its indexed folders available.
    env.fake.unplug("fake:A");
    env.svc.refresh_volumes().unwrap();
    let drives = env.svc.folder_drives().unwrap();
    assert_eq!(drives.len(), 1);
    assert!(!drives[0].online);
    assert_eq!(
        env.svc
            .folder_listing("fake:A", None)
            .unwrap()
            .total_photo_count,
        4
    );
}

#[test]
fn browse_folders_lists_nested_directories_and_rejects_traversal() {
    let mut env = build_env();
    env.svc.refresh_volumes().unwrap();

    // Drive A contains Foto's/2024/2024-06/IMG_2024_DUP.JPG.
    let top = env.svc.browse_folders("fake:A", None).unwrap();
    assert_eq!(top.len(), 1, "{top:?}");
    assert_eq!(top[0].name, "Foto's");
    assert_eq!(top[0].rel_path, "Foto's");
    assert!(top[0].has_children);

    let year = env.svc.browse_folders("fake:A", Some("Foto's")).unwrap();
    assert_eq!(year.len(), 1, "{year:?}");
    assert_eq!(year[0].rel_path, "Foto's/2024");
    assert!(year[0].has_children);

    let month = env
        .svc
        .browse_folders("fake:A", Some("Foto's/2024"))
        .unwrap();
    assert_eq!(month.len(), 1, "{month:?}");
    assert_eq!(month[0].name, "2024-06");
    assert!(!month[0].has_children);

    // Path traversal and unknown drives/folders are refused.
    assert!(env.svc.browse_folders("fake:A", Some("../card")).is_err());
    assert!(env
        .svc
        .browse_folders("fake:A", Some("Foto's/../../card"))
        .is_err());
    assert!(env.svc.browse_folders("fake:nope", None).is_err());
    assert!(env
        .svc
        .browse_folders("fake:A", Some("bestaat niet"))
        .is_err());
}

// --- Removal safety: nothing may delete the last copy of a photo ------------

const DUP: &str = "DCIM/100CANON/IMG_2024_DUP.JPG";
const ON_A: &str = "Foto's/2024/2024-06/IMG_2024_DUP.JPG";

/// Index drive A and give its photo a stored content hash, as after an import.
fn index_a_with_hash(env: &mut Env) {
    env.svc.scan_volume("fake:A").unwrap();
    let photo = env
        .svc
        .store
        .get_photo_by_path("fake:A", ON_A)
        .unwrap()
        .unwrap();
    let hash = kiekbuddy_core::hashing::full_hash_file(&env.drive_a.join(ON_A)).unwrap();
    env.svc
        .store
        .set_photo_content_hash(photo.id, &hash)
        .unwrap();
}

#[test]
fn cleanup_never_counts_a_file_as_its_own_copy() {
    let mut env = build_env();
    index_a_with_hash(&mut env);
    fs::remove_file(env.card_dir.join(DUP)).unwrap();

    let report = env.svc.cleanup_remove("fake:A", &[ON_A.into()]).unwrap();
    assert!(report.removed.is_empty());
    assert_eq!(report.kept[0].reason, "no_saved_copy");
    assert!(env.drive_a.join(ON_A).is_file());
}

#[test]
fn cleanup_does_not_accept_a_copy_on_the_same_drive() {
    let mut env = build_env();
    let second = "Foto's/2024/2024-06/again.JPG";
    fs::copy(env.drive_a.join(ON_A), env.drive_a.join(second)).unwrap();
    index_a_with_hash(&mut env);
    let hash = kiekbuddy_core::hashing::full_hash_file(&env.drive_a.join(second)).unwrap();
    let photo = env
        .svc
        .store
        .get_photo_by_path("fake:A", second)
        .unwrap()
        .unwrap();
    env.svc
        .store
        .set_photo_content_hash(photo.id, &hash)
        .unwrap();

    let report = env
        .svc
        .cleanup_remove("fake:A", &[ON_A.into(), second.into()])
        .unwrap();
    assert!(report.removed.is_empty());
    assert!(env.drive_a.join(ON_A).is_file() && env.drive_a.join(second).is_file());
}

#[test]
fn cleanup_removes_only_with_an_unchanged_copy_elsewhere() {
    let mut env = build_env();
    index_a_with_hash(&mut env);
    let original = fs::read(env.drive_a.join(ON_A)).unwrap();

    // The stored hash is out of date: the copy changed since it was indexed.
    fs::write(env.drive_a.join(ON_A), b"damaged").unwrap();
    let report = env.svc.cleanup_remove("fake:card", &[DUP.into()]).unwrap();
    assert!(report.removed.is_empty());
    assert!(env.card_dir.join(DUP).is_file());

    fs::write(env.drive_a.join(ON_A), original).unwrap();
    let report = env.svc.cleanup_remove("fake:card", &[DUP.into()]).unwrap();
    assert_eq!(report.removed, vec![DUP.to_string()]);
    assert!(env.drive_a.join(ON_A).is_file());
}

#[cfg(unix)]
#[test]
fn cleanup_and_duplicates_see_through_links() {
    let mut env = build_env();
    index_a_with_hash(&mut env);
    // The "copy" on drive A is only a link to the file on the card.
    fs::remove_file(env.drive_a.join(ON_A)).unwrap();
    std::os::unix::fs::symlink(env.card_dir.join(DUP), env.drive_a.join(ON_A)).unwrap();
    let report = env.svc.cleanup_remove("fake:card", &[DUP.into()]).unwrap();
    assert!(report.removed.is_empty());

    std::os::unix::fs::symlink(env.card_dir.join(DUP), env.card_dir.join("link.JPG")).unwrap();
    let report = env
        .svc
        .duplicates_remove("fake:card", "link.JPG", &[DUP.into()], false)
        .unwrap();
    assert!(report.removed.is_empty());
    assert!(env.card_dir.join(DUP).is_file());
}

#[test]
fn imported_photos_can_be_cleaned_from_the_card_after_a_rescan() {
    let mut env = build_env();
    approve_plan(&mut env);
    let rel = "DCIM/100CANON/IMG_2025.JPG";
    let job = env
        .svc
        .start_ingest("fake:card", Some(&[rel.to_string()]), None, &[])
        .unwrap();
    env.svc.run_job(&job.id).unwrap();
    env.svc.scan_volume("fake:B").unwrap();

    let report = env.svc.cleanup_remove("fake:card", &[rel.into()]).unwrap();
    assert_eq!(report.removed, vec![rel.to_string()], "{:?}", report.kept);
}

#[test]
fn keep_both_stays_kept_until_a_new_copy_appears() {
    let mut env = build_env();
    let second = "Foto's/2024/2024-06/again.JPG";
    fs::copy(env.drive_a.join(ON_A), env.drive_a.join(second)).unwrap();
    env.svc.scan_volume("fake:A").unwrap();
    let groups = env.svc.duplicates_scan("fake:A").unwrap();
    let group: Vec<String> = groups[0]
        .copies
        .iter()
        .map(|c| c.rel_path.clone())
        .collect();

    let renamed = env
        .svc
        .duplicates_rename("fake:A", second, "again (copy).JPG", &group)
        .unwrap();
    assert!(env.drive_a.join(&renamed).is_file());
    assert!(env.svc.duplicates_scan("fake:A").unwrap().is_empty());
    assert!(env
        .svc
        .store
        .get_photo_by_path("fake:A", &renamed)
        .unwrap()
        .is_some());

    fs::copy(env.drive_a.join(ON_A), env.drive_a.join("third.JPG")).unwrap();
    env.svc.scan_volume("fake:A").unwrap();
    assert_eq!(
        env.svc.duplicates_scan("fake:A").unwrap()[0].copies.len(),
        3
    );
}

#[test]
fn a_deleted_library_file_is_not_already_saved() {
    let mut env = build_env();
    approve_plan(&mut env);
    index_a_with_hash(&mut env);
    fs::remove_file(env.drive_a.join(ON_A)).unwrap();
    let plan = env
        .svc
        .plan_ingest("fake:card", Some(&[DUP.to_string()]), None)
        .unwrap();
    assert!(plan.conflicts.is_empty());
}

#[cfg(unix)]
#[test]
fn unreadable_folders_on_a_card_are_reported() {
    use std::os::unix::fs::PermissionsExt;
    let env = build_env();
    let locked = env.card_dir.join("DCIM/extra");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let readable_anyway = fs::read_dir(&locked).is_ok(); // running as root
    let scan = env.svc.scan_card("fake:card").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if !readable_anyway {
        assert_eq!(scan.unreadable, vec!["DCIM/extra".to_string()]);
    }
}

#[test]
fn a_thrown_away_file_never_counts_as_a_saved_copy() {
    let mut env = build_env();
    let binned = env.drive_a.join(".Trash-1000/files/IMG_2024_DUP.JPG");
    fs::create_dir_all(binned.parent().unwrap()).unwrap();
    fs::rename(env.drive_a.join(ON_A), &binned).unwrap();

    // Not read into the library.
    env.svc.scan_volume("fake:A").unwrap();
    assert_eq!(env.svc.store.count_photos().unwrap(), 0);

    // An entry left in the index by an older version is not trusted either.
    let hash = kiekbuddy_core::hashing::full_hash_file(&binned).unwrap();
    let id = env
        .svc
        .store
        .upsert_indexed_photo(
            "fake:A",
            ".Trash-1000/files/IMG_2024_DUP.JPG",
            "IMG_2024_DUP.JPG",
            "jpg",
            fs::metadata(&binned).unwrap().len(),
            1,
            None,
            "none",
            Some("x"),
            None,
            "2026-01-01T00:00:00Z",
        )
        .unwrap();
    env.svc.store.set_photo_content_hash(id, &hash).unwrap();
    let report = env.svc.cleanup_remove("fake:card", &[DUP.into()]).unwrap();
    assert!(report.removed.is_empty());
    assert!(env.card_dir.join(DUP).is_file());
}

// --- Saving reliably --------------------------------------------------------

/// Start an import of two card photos to drive B.
fn start_two(env: &mut Env) -> String {
    approve_plan(env);
    let selected = vec![
        "DCIM/100CANON/IMG_2025.JPG".to_string(),
        "DCIM/100CANON/geen_datum.png".to_string(),
    ];
    env.svc
        .start_ingest_to("fake:card", Some(&selected), None, Some("fake:B"), &[])
        .unwrap()
        .id
}

#[test]
fn one_bad_file_does_not_block_the_others() {
    let mut env = build_env();
    let job = start_two(&mut env);
    let first = env.svc.job_items(&job).unwrap()[0].source_path.clone();
    let bytes = fs::read(env.card_dir.join(&first)).unwrap();
    fs::remove_file(env.card_dir.join(&first)).unwrap();

    let out = env.svc.run_job(&job).unwrap();
    assert_eq!((out.done, out.failed, out.remaining), (1, 1, 0));
    assert_eq!(out.failed_files, vec![first.clone()]);
    assert_eq!(env.svc.unfinished_job().unwrap().unwrap().left, 1);

    fs::write(env.card_dir.join(&first), bytes).unwrap();
    assert_eq!(env.svc.run_job(&job).unwrap().state, "done");
    assert!(env.svc.unfinished_job().unwrap().is_none());
}

#[test]
fn a_folder_left_behind_by_an_unplugged_drive_gets_nothing() {
    let mut env = build_env();
    let job = start_two(&mut env);
    let drive = env.drive_b.clone();
    let away = drive.with_file_name("unplugged");
    let roots = env.svc.volume_roots();
    let mut swapped = false;
    let out = kiekbuddy_core::copy::run_job(
        &env.svc.store,
        &job,
        &|id| roots.get(id).cloned(),
        &mut |_, _, _| {
            if !swapped {
                swapped = true;
                fs::rename(&drive, &away).unwrap();
                fs::create_dir(&drive).unwrap();
            }
        },
    )
    .unwrap();
    assert_eq!(out.state, "paused_drive");
    assert_eq!(fs::read_dir(&drive).unwrap().count(), 0);
}

#[test]
fn an_unwanted_unfinished_import_can_be_dismissed() {
    let mut env = build_env();
    let job = start_two(&mut env);
    env.svc
        .store
        .set_job_state(&job, "paused_error", false)
        .unwrap();
    env.svc.abandon_job(&job).unwrap();
    assert!(env.svc.unfinished_job().unwrap().is_none());
    assert!(env.svc.run_job(&job).is_err());
}

#[test]
fn a_typed_folder_is_cleaned_and_cannot_leave_the_drive() {
    let mut env = build_env();
    approve_plan(&mut env);
    let selected = vec!["DCIM/100CANON/IMG_2025.JPG".to_string()];
    let job = env
        .svc
        .start_ingest_to_folder(
            "fake:card",
            Some(&selected),
            None,
            Some("fake:B"),
            Some("Foto's / Vakantie 2026 /"),
            &[],
        )
        .unwrap();
    assert_eq!(
        env.svc.job_items(&job.id).unwrap()[0].dest_path.as_deref(),
        Some("Foto's/Vakantie 2026/IMG_2025.JPG")
    );
    assert!(env
        .svc
        .plan_ingest_to_folder(
            "fake:card",
            None,
            None,
            Some("fake:B"),
            Some("../elsewhere")
        )
        .is_err());
}

#[test]
fn card_images_cannot_read_other_files() {
    let env = build_env();
    fs::write(env.card_dir.join("secret.txt"), "x").unwrap();
    assert!(env.svc.card_photo_bytes("fake:card", "secret.txt").is_err());
    assert!(env
        .svc
        .card_thumbnail_bytes("fake:card", "secret.txt", 320)
        .is_err());
}

#[test]
fn the_viewer_window_contains_the_chosen_photo() {
    let mut env = build_env();
    for i in 0..6 {
        fs::copy(
            env.drive_a.join(ON_A),
            env.drive_a.join(format!("copy{i}.JPG")),
        )
        .unwrap();
    }
    env.svc.scan_volume("fake:A").unwrap();
    let all = env
        .svc
        .viewer_context(&PhotoFilter::default(), 100)
        .unwrap();
    for id in [all[0], all[3], all[6]] {
        let window = env
            .svc
            .viewer_window(&PhotoFilter::default(), id, 3)
            .unwrap();
        assert_eq!(window.len(), 3);
        assert!(window.contains(&id));
    }
}

// --- Deleting unwanted photos -----------------------------------------------

#[test]
fn deleting_goes_to_the_bin_and_can_be_undone() {
    let mut env = build_env();
    env.svc.scan_volume("fake:A").unwrap();
    let report = env
        .svc
        .delete_files("fake:A", &[ON_A.into()], false)
        .unwrap();
    assert_eq!(report.removed, vec![ON_A.to_string()]);
    assert!(!env.drive_a.join(ON_A).exists());
    assert_eq!(env.svc.store.count_photos().unwrap(), 0);

    let back = env.svc.restore_deleted("fake:A", &[ON_A.into()]).unwrap();
    assert_eq!(back, vec![ON_A.to_string()]);
    assert!(env.drive_a.join(ON_A).is_file());
    assert_eq!(env.svc.store.count_photos().unwrap(), 1);
}

#[test]
fn nothing_is_deleted_for_good_unless_that_was_the_question() {
    use std::sync::atomic::Ordering::SeqCst;
    let mut env = build_env();
    let file = env.card_dir.join(DUP);

    // There is a bin, so "for good" is refused.
    assert!(env
        .svc
        .delete_files("fake:card", &[DUP.into()], true)
        .is_err());
    // The bin disappeared after the user was asked: refused too.
    env.fake.trash.no_bin.store(true, SeqCst);
    assert!(env
        .svc
        .delete_files("fake:card", &[DUP.into()], false)
        .is_err());
    assert!(file.is_file());
    assert!(!env.svc.delete_overview("fake:card").unwrap().has_bin);

    let report = env
        .svc
        .delete_files("fake:card", &[DUP.into()], true)
        .unwrap();
    assert_eq!(report.removed.len(), 1);
    assert!(!file.exists());
}

#[test]
fn only_photos_on_the_chosen_drive_can_be_deleted() {
    let mut env = build_env();
    fs::write(env.card_dir.join("notes.txt"), "keep").unwrap();
    let report = env
        .svc
        .delete_files(
            "fake:card",
            &["notes.txt".into(), "../drive_a/x.jpg".into(), "DCIM".into()],
            false,
        )
        .unwrap();
    assert!(report.removed.is_empty());
    assert_eq!(report.kept.len(), 3);
    assert!(env.card_dir.join("notes.txt").is_file());
}

#[cfg(unix)]
#[test]
fn links_are_never_followed_when_deleting() {
    let mut env = build_env();
    std::os::unix::fs::symlink(&env.drive_a, env.card_dir.join("outside")).unwrap();
    std::os::unix::fs::symlink(env.drive_a.join(ON_A), env.card_dir.join("link.JPG")).unwrap();
    let report = env
        .svc
        .delete_files(
            "fake:card",
            &[format!("outside/{ON_A}"), "link.JPG".into()],
            false,
        )
        .unwrap();
    assert!(report.removed.is_empty());
    assert!(env.drive_a.join(ON_A).is_file());
}

#[test]
fn the_overview_says_which_photos_are_saved_elsewhere() {
    let mut env = build_env();
    env.svc.scan_volume("fake:A").unwrap();
    assert_eq!(
        env.svc.delete_overview("fake:card").unwrap().saved,
        vec![DUP.to_string()]
    );
}

/// Uses the real system Trash, so it only runs when asked for.
#[cfg(target_os = "linux")]
#[test]
#[ignore]
fn system_trash_moves_and_restores() {
    use kiekbuddy_core::platform::Trash;
    let dir = tempfile::tempdir_in(std::env::var("HOME").unwrap()).unwrap();
    let file = fs::canonicalize(dir.path())
        .unwrap()
        .join("kiekbuddy-test.jpg");
    fs::write(&file, b"test").unwrap();
    let trash = kiekbuddy_platform::trash::SystemTrash;
    assert!(trash.has_bin(dir.path()));
    trash.move_to_bin(&file).unwrap();
    assert!(!file.exists());
    assert_eq!(trash.restore(&[file.clone()]).unwrap(), vec![file.clone()]);
    assert_eq!(fs::read(&file).unwrap(), b"test");
}

// --- A collection as people really keep it ---------------------------------

#[test]
fn app_and_hidden_folders_are_not_counted_as_photos() {
    let mut env = build_env();
    env.svc.scan_volume("fake:A").unwrap();
    let before = env.svc.store.count_photos().unwrap();
    for dir in [
        ".cache",
        "node_modules/x",
        "Users/jo/AppData/Local",
        "Vakantie/appdata",
    ] {
        let dir = env.drive_a.join(dir);
        fs::create_dir_all(&dir).unwrap();
        fs::copy(env.drive_a.join(ON_A), dir.join("x.jpg")).unwrap();
    }
    env.svc.scan_volume("fake:A").unwrap();
    // Only the folder that merely is called "appdata" counts.
    assert_eq!(env.svc.store.count_photos().unwrap(), before + 1);
}

#[test]
fn work_on_the_side_sees_the_same_drives_and_library() {
    let mut env = build_env();
    env.svc.refresh_volumes().unwrap();
    env.svc.scan_volume("fake:A").unwrap();
    let store = kiekbuddy_core::db::Store::open_in_memory().unwrap();
    let worker = env.svc.worker(store);
    assert_eq!(worker.roots, env.svc.roots);
    assert!(!worker.scan_card("fake:card").unwrap().photos.is_empty());
    assert_eq!(
        env.svc.locate_folder(&env.card_dir.join("DCIM")),
        Some(("fake:card".to_string(), "DCIM".to_string()))
    );
}

#[test]
fn undated_photos_are_listed_folder_by_folder() {
    let mut env = build_env();
    for rel in ["u/a/1.jpg", "u/a/sub/2.jpg", "u/a/3.jpg"] {
        let file = env.drive_a.join(rel);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, rel).unwrap();
    }
    env.svc.scan_volume("fake:A").unwrap();
    let folders: Vec<String> = env
        .svc
        .library(&kiekbuddy_core::model::PhotoFilter {
            unknown_date: true,
            ..Default::default()
        })
        .unwrap()
        .into_iter()
        .map(|i| {
            i.photo
                .rel_path
                .rsplit_once('/')
                .map_or(String::new(), |p| p.0.into())
        })
        .filter(|dir| dir.starts_with("u/"))
        .collect();
    assert_eq!(folders, ["u/a", "u/a", "u/a/sub"]);
}

#[test]
fn extra_copies_go_to_the_bin_and_can_be_put_back() {
    let mut env = build_env();
    fs::copy(env.card_dir.join(DUP), env.card_dir.join("DCIM/copy.JPG")).unwrap();
    // There is a bin, so "for good" is refused.
    assert!(env
        .svc
        .duplicates_remove("fake:card", DUP, &["DCIM/copy.JPG".into()], true)
        .is_err());
    let report = env
        .svc
        .duplicates_remove("fake:card", DUP, &["DCIM/copy.JPG".into()], false)
        .unwrap();
    assert_eq!(report.removed.len(), 1);
    assert!(!env.card_dir.join("DCIM/copy.JPG").exists());
    let back = env
        .svc
        .restore_deleted("fake:card", &["DCIM/copy.JPG".into()])
        .unwrap();
    assert_eq!(back.len(), 1);
    assert!(env.card_dir.join(DUP).is_file());
}

#[test]
fn stopping_keeps_the_photos_that_were_not_reached() {
    let env = build_env();
    fs::copy(env.card_dir.join(DUP), env.card_dir.join("DCIM/copy.JPG")).unwrap();
    env.svc.duplicates_scan("fake:card").unwrap();
    let (done, total) = env.svc.task.counts();
    assert!(total >= 2 && done == total);
    let ticket = env.svc.task.start();
    env.svc.task.stop();
    assert!(env.svc.task.stopped(ticket));
    // A task begun after the stop runs normally.
    assert!(env.svc.cleanup_verify("fake:card", &[DUP.into()]).is_ok());
}

#[test]
fn a_deleted_photo_leaves_every_list_until_it_is_put_back() {
    let mut env = build_env();
    env.svc.scan_volume("fake:A").unwrap();
    let all = PhotoFilter::default();
    env.svc
        .delete_files("fake:A", &[ON_A.into()], false)
        .unwrap();
    assert!(env.svc.library(&all).unwrap().is_empty());
    // An emptied drive is still a known one: it is not read from scratch.
    assert!(env.svc.cleanup_scan("fake:A").unwrap().is_empty());

    env.svc.restore_deleted("fake:A", &[ON_A.into()]).unwrap();
    assert_eq!(env.svc.library(&all).unwrap().len(), 1);
    assert_eq!(env.svc.cleanup_scan("fake:A").unwrap().len(), 1);
}

#[test]
fn a_photo_removed_outside_the_app_disappears_when_deleting_it() {
    let mut env = build_env();
    env.svc.scan_volume("fake:A").unwrap();
    fs::remove_file(env.drive_a.join(ON_A)).unwrap();
    let report = env
        .svc
        .delete_files("fake:A", &[ON_A.into()], false)
        .unwrap();
    assert_eq!(report.kept[0].reason, "missing_on_source");
    assert!(env.svc.library(&PhotoFilter::default()).unwrap().is_empty());
}

#[test]
fn a_card_is_counted_before_it_is_read() {
    let env = build_env();
    let count = env.svc.count_card("fake:card").unwrap();
    let scan = env.svc.scan_card("fake:card").unwrap();
    assert_eq!(count.photos, scan.photos.len());
    assert_eq!(count.total_bytes, scan.total_bytes);
    assert!(!count.samples.is_empty());
}

#[test]
fn the_plan_names_exactly_the_folders_that_are_made() {
    let mut env = build_env();
    let folder = "Foto's/Vakantie: 1";
    for chosen in [None, Some(folder)] {
        let plan = env
            .svc
            .plan_ingest_to_folder("fake:card", None, None, Some("fake:B"), chosen)
            .unwrap();
        assert!(plan.folders.iter().all(|f| !f.exists));
        let job = env
            .svc
            .start_ingest_to_folder("fake:card", None, None, Some("fake:B"), chosen, &[])
            .unwrap();
        let out = env.svc.run_job(&job.id).unwrap();
        assert_eq!(
            out.done,
            plan.folders.iter().map(|f| f.photos).sum::<usize>()
        );
        for f in &plan.folders {
            let files = fs::read_dir(env.drive_b.join(&f.path)).unwrap().count();
            assert_eq!(files, f.photos, "{}", f.path);
        }
        env.svc.undo_job(&job.id).unwrap();
    }
}

#[test]
fn photos_can_go_into_a_folder_that_is_already_there() {
    let env = build_env();
    fs::create_dir_all(env.drive_b.join("Mijn map/Zomer")).unwrap();
    let plan = env
        .svc
        .plan_ingest_to_folder(
            "fake:card",
            None,
            None,
            Some("fake:B"),
            Some("Mijn map/Zomer"),
        )
        .unwrap();
    assert_eq!(plan.folders.len(), 1);
    assert_eq!(plan.folders[0].path, "Mijn map/Zomer");
    assert!(plan.folders[0].exists);
}

#[test]
fn changes_made_outside_kiekbuddy_are_noticed() {
    let mut env = build_env();
    let folder = env.drive_a.join("Foto's/2024/2024-06");
    assert_eq!(env.svc.scan_volume("fake:A").unwrap().photos_new, 1);
    let still = env.svc.scan_volume("fake:A").unwrap();
    assert_eq!((still.photos_new, still.missing_marked), (0, 0));

    // Copied, renamed and deleted with the file manager.
    let photo = folder.join("IMG_2024_DUP.JPG");
    fs::copy(&photo, folder.join("nieuw.JPG")).unwrap();
    let after = env.svc.scan_volume("fake:A").unwrap();
    assert_eq!((after.photos_new, after.missing_marked), (1, 0));
    fs::rename(&photo, folder.join("andere naam.JPG")).unwrap();
    let after = env.svc.scan_volume("fake:A").unwrap();
    assert_eq!((after.photos_new, after.missing_marked), (1, 1));
    fs::rename(folder.join("andere naam.JPG"), &photo).unwrap();
    let after = env.svc.scan_volume("fake:A").unwrap();
    assert_eq!((after.photos_new, after.missing_marked), (1, 1));
    assert_eq!(env.svc.store.count_photos().unwrap(), 2);

    // An empty mount point is not "everything was deleted".
    let aside = env.drive_a.with_extension("aside");
    fs::rename(&env.drive_a, &aside).unwrap();
    fs::create_dir(&env.drive_a).unwrap();
    assert!(env.svc.scan_volume("fake:A").is_err());
    assert_eq!(env.svc.store.count_photos().unwrap(), 2);
}

#[test]
fn a_folder_photos_were_saved_in_is_kept_up_to_date() {
    let mut env = build_env();
    let save = |env: &mut Env, folder: Option<&str>| {
        let job = env
            .svc
            .start_ingest_to_folder("fake:card", None, None, Some("fake:B"), folder, &[])
            .unwrap();
        assert!(env.svc.run_job(&job.id).unwrap().done > 0);
        job.id
    };
    let job = save(&mut env, None);
    let s = env.svc.settings().unwrap();
    assert_eq!(s.index_volumes, ["fake:B"]);
    assert_eq!(s.index_roots_by_volume["fake:B"], ["Foto's"]);
    assert_eq!(s.destination_volume_id.as_deref(), Some("fake:B"));

    // Someone adds a photo there with the file manager.
    testutil::write_jpeg(&env.drive_b.join("Foto's/zelf gekopieerd.jpg"), [9, 9, 9]);
    assert_eq!(env.svc.scan_volume("fake:B").unwrap().photos_new, 1);

    // After undoing everything the folder is gone; that is not an error.
    fs::remove_file(env.drive_b.join("Foto's/zelf gekopieerd.jpg")).unwrap();
    env.svc.undo_job(&job).unwrap();
    let _ = fs::remove_dir_all(env.drive_b.join("Foto's"));
    fs::create_dir_all(env.drive_b.join("Mijn map/Zomer")).unwrap();
    env.svc.scan_volume("fake:B").unwrap();
    assert_eq!(env.svc.store.count_photos().unwrap(), 0);

    // A folder the user picked is added by itself, once.
    let job = save(&mut env, Some("Mijn map/Zomer"));
    env.svc.undo_job(&job).unwrap();
    save(&mut env, Some("Mijn map/Zomer"));
    let s = env.svc.settings().unwrap();
    assert_eq!(
        s.index_roots_by_volume["fake:B"],
        ["Foto's", "Mijn map/Zomer"]
    );
}

#[test]
fn thumbnails_are_prepared_before_anyone_scrolls() {
    let mut env = build_env();
    let mut s = env.svc.settings().unwrap();
    s.index_volumes = vec!["fake:A".into()];
    env.svc.save_settings(&s).unwrap();
    fs::write(env.drive_a.join("kapot.jpg"), b"geen foto").unwrap();
    env.svc.scan_volume("fake:A").unwrap();
    let id = env.svc.store.list_photos(&Default::default()).unwrap()[0].id;
    let quick = env.svc.photo_source(id).unwrap().quick().unwrap();
    assert!(!quick.is_some_and(|q| q.ready));

    assert_eq!(env.svc.prepare_thumbs(&mut || false).unwrap(), 0);
    assert_eq!(env.svc.prepare_thumbs(&mut || true).unwrap(), 1);
    // The unreadable one is not tried again and again.
    let mut asked = 0;
    let made = env.svc.prepare_thumbs(&mut || {
        asked += 1;
        true
    });
    assert_eq!((made.unwrap(), asked), (0, 0));
    let quick = env.svc.photo_source(id).unwrap().quick().unwrap();
    assert!(quick.unwrap().ready);
    // Also without the drive.
    env.fake.unplug("fake:A");
    env.svc.refresh_volumes().unwrap();
    assert!(env.svc.image_bytes(id, "thumb").is_ok());
}

#[test]
fn an_old_list_of_drives_does_not_bring_back_an_ejected_card() {
    let mut env = build_env();
    let (lister, ejects) = env.svc.volume_lister();
    let old = lister.list().unwrap();
    env.svc.eject_volume("fake:card").unwrap();
    let now = env.svc.apply_volumes(old, ejects).unwrap();
    assert!(!now.iter().any(|v| v.volume.id == "fake:card" && v.online));
}
