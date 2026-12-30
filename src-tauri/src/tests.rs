use crate::archive;
use crate::checkpoint::{self, CheckpointWriter};
use crate::dates;
use crate::matcher::{self, DetailedMatch};
use crate::models::{
    AlbumMode, AmbiguousRule, DuplicateRule, MissingDateRule, OutputMode, ProcessProgress,
    ReviewDecisions, SuspiciousDateRule, TimezoneMode,
};
use crate::processor::{self, CancelToken, ExportCancelState, ProgressSink};
use crate::scanner;
use crate::timezone;
use crate::updater;
use chrono::{DateTime, Datelike, Timelike};
use flate2::Compression;
use flate2::write::GzEncoder;
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
#[cfg(target_os = "macos")]
use std::time::UNIX_EPOCH;
use tar::{Builder as TarBuilder, Header as TarHeader};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// Generates a minimal spec-valid 1x1 grayscale JPEG with a unique COM marker byte
/// so `infer`, `kamadak-exif`, and real `ExifTool` all accept and write metadata to it.
fn valid_jpeg_bytes(seed: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(160);
    // SOI
    out.extend_from_slice(&[0xFF, 0xD8]);
    // APP0 JFIF (16 bytes)
    out.extend_from_slice(&[
        0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x01, 0x00, 0x48, 0x00,
        0x48, 0x00, 0x00,
    ]);
    // COM unique seed (3 bytes: len=3 + 1 payload byte)
    out.extend_from_slice(&[0xFF, 0xFE, 0x00, 0x03, seed]);
    // DQT (67 bytes: 2 len + 1 PqTq + 64 table bytes)
    out.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x00]);
    out.extend_from_slice(&[0x08; 64]);
    // SOF0 1x1 grayscale (11 bytes)
    out.extend_from_slice(&[
        0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01, 0x11, 0x00,
    ]);
    // DHT DC table 0 (20 bytes)
    out.extend_from_slice(&[
        0xFF, 0xC4, 0x00, 0x14, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ]);
    // DHT AC table 0 (20 bytes)
    out.extend_from_slice(&[
        0xFF, 0xC4, 0x00, 0x14, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ]);
    // SOS (8 bytes) + minimal 1x1 entropy data + EOI
    out.extend_from_slice(&[
        0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00, 0x00, 0xFF, 0xD9,
    ]);
    out
}

fn sample_jpeg_with_exif_datetime() -> Vec<u8> {
    let mut bytes = vec![
        0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x36, b'E', b'x', b'i', b'f', 0x00, 0x00, b'M', b'M', 0x00,
        0x2A, 0x00, 0x00, 0x00, 0x08, 0x00, 0x01, 0x01, 0x32, 0x00, 0x02, 0x00, 0x00, 0x00, 0x14,
        0x00, 0x00, 0x00, 0x1A, 0x00, 0x00, 0x00, 0x00,
    ];
    bytes.extend_from_slice(b"2023:11:14 22:13:20\0");
    bytes.extend_from_slice(&[0xFF, 0xD9]);
    bytes
}

fn png_chunk(chunk_type: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut crc = flate2::Crc::new();
    crc.update(chunk_type);
    crc.update(data);
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc.sum().to_be_bytes());
    out
}

fn sample_png_bytes() -> Vec<u8> {
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    // 1x1 8-bit grayscale IHDR
    out.extend_from_slice(&png_chunk(
        b"IHDR",
        &[0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0],
    ));
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&[0, 0]).unwrap();
    let compressed = encoder.finish().unwrap();
    out.extend_from_slice(&png_chunk(b"IDAT", &compressed));
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    out
}

fn append_tar_bytes<W: Write>(tar: &mut TarBuilder<W>, path: &str, data: &[u8]) {
    let mut header = TarHeader::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    tar.append_data(&mut header, path, data).unwrap();
}

fn default_test_decisions() -> ReviewDecisions {
    ReviewDecisions {
        missing_date_rule: MissingDateRule::ParseFilename,
        duplicate_rule: DuplicateRule::KeepFirst,
        ambiguous_rule: AmbiguousRule::Skip,
        skip_trash: true,
        write_favorites: true,
        write_people_tags: true,
        output_mode: OutputMode::YearMonth,
        album_mode: AlbumMode::Hardlink,
        fix_wrong_extensions: true,
        skip_corrupted: true,
        suspicious_date_rule: SuspiciousDateRule::KeepAsIs,
        timezone_mode: TimezoneMode::GpsThenLocal,
    }
}

struct RecordingSink {
    events: Mutex<Vec<ProcessProgress>>,
    cancel_on_stage: Option<(String, CancelToken)>,
}

impl RecordingSink {
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            cancel_on_stage: None,
        }
    }

    fn cancelling_on_stage(stage: &str, token: CancelToken) -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            cancel_on_stage: Some((stage.to_string(), token)),
        }
    }
}

impl ProgressSink for RecordingSink {
    fn emit(&self, progress: ProcessProgress) {
        if let Some((ref target_stage, ref token)) = self.cancel_on_stage
            && progress.stage == *target_stage
        {
            token.cancel();
        }
        self.events.lock().unwrap().push(progress);
    }
}

#[test]
fn matches_supplemental_truncations_counters_edited_and_live_photos() {
    let dir = PathBuf::from("Takeout/Google Photos/Photos from 2024");
    let mut jsons = HashSet::new();

    let j_exact = dir.join("IMG_0001.jpg.supplemental-metadata.json");
    let j_trunc = dir.join("IMG_0002.jpg.suppl.json");
    let j_counter = dir.join("IMG_0003.jpg.supplemental-met(1).json");
    let j_live = dir.join("IMG_0004.HEIC.supplemental-metadata.json");

    for j in [&j_exact, &j_trunc, &j_counter, &j_live] {
        jsons.insert(j.clone());
    }
    let index = matcher::build_json_index(&jsons);

    assert_eq!(
        matcher::match_sidecar_detailed(&dir.join("IMG_0001.jpg"), &jsons, &index),
        DetailedMatch::Matched(j_exact.clone())
    );
    assert_eq!(
        matcher::match_sidecar_detailed(&dir.join("IMG_0002.jpg"), &jsons, &index),
        DetailedMatch::Matched(j_trunc)
    );
    assert_eq!(
        matcher::match_sidecar_detailed(&dir.join("IMG_0003(1).jpg"), &jsons, &index),
        DetailedMatch::Matched(j_counter)
    );
    assert_eq!(
        matcher::match_sidecar_detailed(&dir.join("IMG_0001-bearbeitet.jpg"), &jsons, &index),
        DetailedMatch::Matched(j_exact)
    );
    assert_eq!(
        matcher::match_sidecar_detailed(&dir.join("IMG_0004.MOV"), &jsons, &index),
        DetailedMatch::Matched(j_live)
    );
}

#[test]
fn detects_trash_folders_across_locales() {
    assert!(matcher::is_in_trash_folder(Path::new(
        "Takeout/Google Photos/Trash/IMG_1.jpg"
    )));
    assert!(matcher::is_in_trash_folder(Path::new(
        "Takeout/Google Photos/Bin/IMG_1.jpg"
    )));
    assert!(matcher::is_in_trash_folder(Path::new(
        "Takeout/Google Photos/Papierkorb/IMG_1.jpg"
    )));
    assert!(!matcher::is_in_trash_folder(Path::new(
        "Takeout/Google Photos/Photos from 2024/IMG_1.jpg"
    )));
}

#[test]
fn resolves_gps_timezones_and_historical_dst() {
    // 2023-11-14 22:13:20 UTC in Kolkata (IST +05:30) -> 2023-11-15 03:43:20
    let ist =
        timezone::resolve_utc_timestamp(1_700_000_000, Some((22.5726, 88.3639)), "gps_then_local")
            .unwrap();
    assert_eq!(ist.offset.as_deref(), Some("+05:30"));
    assert_eq!(
        (
            ist.local_dt.day(),
            ist.local_dt.hour(),
            ist.local_dt.minute()
        ),
        (15, 3, 43)
    );

    // Summer in New York (EDT -04:00): 2023-07-15 16:00:00 UTC -> 12:00:00 local
    let ny_summer =
        timezone::resolve_utc_timestamp(1_689_436_800, Some((40.7128, -74.0060)), "gps_then_local")
            .unwrap();
    assert_eq!(ny_summer.offset.as_deref(), Some("-04:00"));
    assert_eq!(ny_summer.local_dt.hour(), 12);

    // Winter in New York (EST -05:00): 2023-01-15 16:00:00 UTC -> 11:00:00 local
    let ny_winter =
        timezone::resolve_utc_timestamp(1_673_798_400, Some((40.7128, -74.0060)), "gps_then_local")
            .unwrap();
    assert_eq!(ny_winter.offset.as_deref(), Some("-05:00"));
    assert_eq!(ny_winter.local_dt.hour(), 11);

    // Explicit UTC mode
    let utc =
        timezone::resolve_utc_timestamp(1_700_000_000, Some((22.5726, 88.3639)), "utc").unwrap();
    assert_eq!(utc.offset.as_deref(), Some("+00:00"));
    assert_eq!(utc.local_dt, utc.utc_dt);
}

#[test]
fn normalizes_multi_folder_paths_and_blocks_tar_slip() {
    let expected = PathBuf::from("Takeout/Google Photos/Photos from 2023/a.jpg");
    assert_eq!(
        archive::normalize_logical_path(
            Path::new("Takeout/Google Photos/Photos from 2023/a.jpg"),
            Some("Takeout 1")
        ),
        expected
    );
    assert_eq!(
        archive::normalize_logical_path(
            Path::new("Google Photos/Photos from 2023/a.jpg"),
            Some("Takeout")
        ),
        expected
    );
    assert_eq!(
        archive::normalize_logical_path(Path::new("Photos from 2023/a.jpg"), Some("Google Photos")),
        expected
    );

    assert!(archive::sanitize_tar_path(Path::new("../evil.jpg")).is_none());
    assert!(archive::sanitize_tar_path(Path::new("/abs/path.jpg")).is_none());
    assert_eq!(
        archive::sanitize_tar_path(Path::new("./Takeout/a.jpg")),
        Some(PathBuf::from("Takeout/a.jpg"))
    );
}

#[test]
fn parses_filename_and_folder_dates_and_flags_suspicious_timestamps() {
    let dt1 = dates::parse_date_from_filename(Path::new("IMG_20230715_143022.jpg")).unwrap();
    assert_eq!((dt1.year(), dt1.month(), dt1.day()), (2023, 7, 15));

    let dt2 = dates::parse_date_from_filename(Path::new("IMG-20211225-WA0014.jpg")).unwrap();
    assert_eq!((dt2.year(), dt2.month(), dt2.day()), (2021, 12, 25));

    let dt3 =
        dates::parse_year_from_folder(Path::new("Takeout/Google Photos/Photos from 2019/x.jpg"))
            .unwrap();
    assert_eq!(dt3.year(), 2019);

    assert!(dates::check_suspicious_unix_timestamp(0).is_some());
    assert!(dates::check_suspicious_unix_timestamp(4_102_444_800).is_some());
    assert!(dates::check_suspicious_unix_timestamp(1_700_000_000).is_none());
}

#[test]
fn smart_exif_skip_matches_intact_exif_and_rejects_mismatches() {
    let jpg = sample_jpeg_with_exif_datetime();
    let matching_ts = DateTime::from_timestamp(1_700_000_000, 0).map(|d| d.naive_utc());
    let different_ts = DateTime::from_timestamp(1_600_000_000, 0).map(|d| d.naive_utc());

    assert!(dates::embedded_exif_matches(&jpg, matching_ts, None, None));
    assert!(!dates::embedded_exif_matches(
        &jpg,
        matching_ts,
        Some("+05:30"),
        None
    ));
    assert!(!dates::embedded_exif_matches(
        &jpg,
        different_ts,
        None,
        None
    ));
    assert!(!dates::embedded_exif_matches(
        &jpg,
        matching_ts,
        None,
        Some((22.5726, 88.3639))
    ));
}

#[test]
fn detects_mismatched_magic_byte_extensions() {
    let png = sample_png_bytes();
    let jpg = valid_jpeg_bytes(1);

    assert_eq!(
        archive::detect_wrong_extension(Path::new("photo.jpg"), &png),
        Some("png")
    );
    assert_eq!(
        archive::detect_wrong_extension(Path::new("photo.png"), &png),
        None
    );
    assert_eq!(
        archive::detect_wrong_extension(Path::new("photo.jpg"), &jpg),
        None
    );
    assert_eq!(
        archive::detect_wrong_extension(Path::new("raw_shot.dng"), &png),
        None
    );
}

#[test]
fn scans_multiple_zips_with_cross_zip_matching_dedup_and_health_audit() {
    let temp_dir =
        std::env::temp_dir().join(format!("takeout_studio_zip_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).unwrap();

    let zip1_path = temp_dir.join("takeout-001.zip");
    let zip2_path = temp_dir.join("takeout-002.zip");

    let photo_bytes = valid_jpeg_bytes(42);
    let png_disguised_bytes = sample_png_bytes();
    let opts = SimpleFileOptions::default();

    {
        let mut z1 = ZipWriter::new(File::create(&zip1_path).unwrap());
        z1.start_file("Takeout/Google Photos/Photos from 2023/IMG_1001.jpg", opts)
            .unwrap();
        z1.write_all(&photo_bytes).unwrap();
        z1.start_file("Takeout/Google Photos/Photos from 2023/BROKEN.jpg", opts)
            .unwrap();
        z1.start_file("Takeout/Google Photos/Photos from 2023/FAKE_JPG.jpg", opts)
            .unwrap();
        z1.write_all(&png_disguised_bytes).unwrap();
        z1.start_file("Takeout/Google Photos/Trash/DELETED.jpg", opts)
            .unwrap();
        z1.write_all(&valid_jpeg_bytes(99)).unwrap();
        z1.finish().unwrap();
    }

    {
        let mut z2 = ZipWriter::new(File::create(&zip2_path).unwrap());
        z2.start_file(
            "Takeout/Google Photos/Photos from 2023/IMG_1001.jpg.supplemental-metadata.json",
            opts,
        )
        .unwrap();
        z2.write_all(br#"{"photoTakenTime":{"timestamp":"1700000000"}}"#)
            .unwrap();
        z2.start_file(
            "Takeout/Google Photos/Photos from 2023/FAKE_JPG.jpg.json",
            opts,
        )
        .unwrap();
        z2.write_all(br#"{"photoTakenTime":{"timestamp":"4070908800"}}"#)
            .unwrap();
        z2.start_file("Takeout/Google Photos/Trip Album/IMG_1001.jpg", opts)
            .unwrap();
        z2.write_all(&photo_bytes).unwrap();
        z2.finish().unwrap();
    }

    let summary = scanner::scan_sources(&[
        zip1_path.to_string_lossy().into_owned(),
        zip2_path.to_string_lossy().into_owned(),
    ])
    .expect("Multi-ZIP scan should succeed");

    assert!(summary.is_zip_archive);
    assert_eq!(summary.source_mode, "multi_zip");
    assert_eq!(summary.photos_found, 4);
    assert_eq!(summary.trash_files_found, 1);
    assert_eq!(summary.ready_to_process, 2);
    assert_eq!(summary.possible_duplicates, 1);
    assert_eq!(summary.corrupted_files_found, 1);
    assert_eq!(summary.wrong_extensions_found, 1);
    assert_eq!(summary.suspicious_dates_found, 1);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn scans_tgz_and_creates_album_hardlink() {
    let temp_dir =
        std::env::temp_dir().join(format!("takeout_studio_tgz_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).unwrap();

    let tgz1 = temp_dir.join("takeout-001.tgz");
    let tgz2 = temp_dir.join("takeout-002.tar.gz");
    let photo_bytes = valid_jpeg_bytes(77);

    {
        let gz = GzEncoder::new(File::create(&tgz1).unwrap(), Compression::fast());
        let mut tar = TarBuilder::new(gz);
        append_tar_bytes(
            &mut tar,
            "Takeout/Google Photos/Photos from 2024/IMG_2001.jpg",
            &photo_bytes,
        );
        append_tar_bytes(
            &mut tar,
            "Takeout/Google Photos/Photos from 2024/BAD.jpg",
            &sample_png_bytes(),
        );
        tar.into_inner().unwrap().finish().unwrap();
    }

    {
        let gz = GzEncoder::new(File::create(&tgz2).unwrap(), Compression::fast());
        let mut tar = TarBuilder::new(gz);
        append_tar_bytes(
            &mut tar,
            "Takeout/Google Photos/Photos from 2024/IMG_2001.jpg.supplemental-metadata.json",
            br#"{"photoTakenTime":{"timestamp":"1700000000"}}"#,
        );
        append_tar_bytes(
            &mut tar,
            "Takeout/Google Photos/Vacation/IMG_2001.jpg",
            &photo_bytes,
        );
        tar.into_inner().unwrap().finish().unwrap();
    }

    let summary = scanner::scan_sources(&[
        tgz1.to_string_lossy().into_owned(),
        tgz2.to_string_lossy().into_owned(),
    ])
    .expect("Multi-TGZ scan should succeed");

    assert!(summary.is_zip_archive);
    assert_eq!(summary.source_mode, "multi_tgz");
    assert_eq!(summary.photos_found, 3);
    assert_eq!(summary.ready_to_process, 1);
    assert_eq!(summary.possible_duplicates, 1);
    assert_eq!(summary.wrong_extensions_found, 1);

    let primary = temp_dir.join("primary.jpg");
    let album_link = temp_dir.join("album_link.jpg");
    fs::write(&primary, &photo_bytes).unwrap();
    processor::create_album_hardlink(&primary, &album_link).unwrap();
    assert_eq!(fs::read(&album_link).unwrap(), photo_bytes);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn checkpoint_recovers_from_truncated_crash_line_size_mismatch_and_config_changes() {
    let temp_dir =
        std::env::temp_dir().join(format!("takeout_studio_ckpt_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(temp_dir.join("2024/01")).unwrap();

    let exported_ok = temp_dir.join("2024/01/IMG_01.jpg");
    let deleted_later = temp_dir.join("2024/01/IMG_02.jpg");
    let truncated_later = temp_dir.join("2024/01/IMG_03.jpg");
    fs::write(&exported_ok, b"valid").unwrap();
    fs::write(&deleted_later, b"temp").unwrap();
    fs::write(&truncated_later, b"full-exported-content").unwrap();

    let decisions = default_test_decisions();

    let hash = checkpoint::compute_config_hash(&decisions, &[]);
    {
        let writer = CheckpointWriter::open_with_seed(&temp_dir, &hash, &[]).unwrap();
        writer
            .record("Takeout/IMG_01.jpg::5", &temp_dir, &exported_ok, true, 1)
            .unwrap();
        writer
            .record("Takeout/IMG_02.jpg::4", &temp_dir, &deleted_later, true, 0)
            .unwrap();
        writer
            .record(
                "Takeout/IMG_03.jpg::21",
                &temp_dir,
                &truncated_later,
                true,
                0,
            )
            .unwrap();
        writer.flush_and_sync().unwrap();
    }

    // Simulate a sudden power cut: partial JSON line, one deleted file, and one truncated file
    let mut raw = OpenOptions::new()
        .append(true)
        .open(checkpoint::checkpoint_path(&temp_dir))
        .unwrap();
    raw.write_all(br#"{"type":"done","key":"TRUNCATED"#)
        .unwrap();
    drop(raw);
    fs::remove_file(&deleted_later).unwrap();
    fs::write(&truncated_later, b"cut").unwrap();

    // Only IMG_01.jpg should survive validation (IMG_02 missing, IMG_03 size changed)
    let info = checkpoint::inspect_checkpoint(&temp_dir, &[], Some(&decisions)).unwrap();
    assert_eq!(info.completed_count, 1);
    assert!(info.config_matches);

    // Changing output_mode should flag config_matches = false
    let mut changed = decisions.clone();
    changed.output_mode = OutputMode::Flat;
    let info_changed = checkpoint::inspect_checkpoint(&temp_dir, &[], Some(&changed)).unwrap();
    assert!(!info_changed.config_matches);

    checkpoint::remove_checkpoint(&temp_dir);
    assert!(!checkpoint::checkpoint_path(&temp_dir).exists());

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn ignores_macos_metadata_artifacts_in_folders_and_zips() {
    assert!(archive::is_macos_metadata_artifact(Path::new(".DS_Store")));
    assert!(archive::is_macos_metadata_artifact(Path::new(
        "Takeout/Google Photos/.DS_Store"
    )));
    assert!(archive::is_macos_metadata_artifact(Path::new(
        "Takeout/Google Photos/._IMG_0001.jpg"
    )));
    assert!(archive::is_macos_metadata_artifact(Path::new(
        "__MACOSX/Takeout/Google Photos/IMG_0001.jpg"
    )));
    assert!(!archive::is_macos_metadata_artifact(Path::new(
        "Takeout/Google Photos/IMG_0001.jpg"
    )));

    let temp_dir =
        std::env::temp_dir().join(format!("takeout_studio_macos_junk_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    let photos_dir = temp_dir.join("Takeout/Google Photos/Photos from 2024");
    fs::create_dir_all(&photos_dir).unwrap();

    fs::write(photos_dir.join("IMG_0001.jpg"), valid_jpeg_bytes(7)).unwrap();
    fs::write(
        photos_dir.join("IMG_0001.jpg.supplemental-metadata.json"),
        br#"{"photoTakenTime":{"timestamp":"1700000000"}}"#,
    )
    .unwrap();
    fs::write(photos_dir.join(".DS_Store"), b"junk").unwrap();
    fs::write(photos_dir.join("._IMG_0001.jpg"), b"appledouble").unwrap();

    let macosx_dir = temp_dir.join("__MACOSX/Takeout/Google Photos");
    fs::create_dir_all(&macosx_dir).unwrap();
    fs::write(macosx_dir.join("IMG_0001.jpg"), b"resourcefork").unwrap();

    let summary = scanner::scan_sources(&[temp_dir.to_string_lossy().into_owned()])
        .expect("Folder scan should succeed");

    assert_eq!(summary.photos_found, 1);
    assert_eq!(summary.ready_to_process, 1);
    assert_eq!(summary.corrupted_files_found, 0);
    assert_eq!(summary.ignored_files, 0);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn rejects_overlapping_source_and_destination_paths() {
    let temp_dir = std::env::temp_dir().join(format!(
        "takeout_studio_overlap_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_dir);

    let src_dir = temp_dir.join("Takeout");
    let nested_dest = src_dir.join("Restored");
    let sibling_dest = temp_dir.join("Restored");
    let zip_file = temp_dir.join("takeout-001.zip");

    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&sibling_dest).unwrap();
    fs::write(&zip_file, b"placeholder").unwrap();

    let src_str = src_dir.to_string_lossy().into_owned();

    assert!(
        processor::validate_source_dest_overlap(std::slice::from_ref(&src_str), &src_str).is_err()
    );
    assert!(
        processor::validate_source_dest_overlap(
            std::slice::from_ref(&src_str),
            &nested_dest.to_string_lossy()
        )
        .is_err()
    );
    assert!(
        processor::validate_source_dest_overlap(
            std::slice::from_ref(&src_str),
            &temp_dir.to_string_lossy()
        )
        .is_err()
    );
    assert!(
        processor::validate_source_dest_overlap(&[src_str], &sibling_dest.to_string_lossy())
            .is_ok()
    );
    assert!(
        processor::validate_source_dest_overlap(
            &[zip_file.to_string_lossy().into_owned()],
            &sibling_dest.to_string_lossy()
        )
        .is_ok()
    );

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn rejects_control_chars_in_archive_paths_and_exiftool_args() {
    assert!(archive::has_unsafe_path_chars(Path::new(
        "Takeout/bad\nname.jpg"
    )));
    assert!(archive::has_unsafe_path_chars(Path::new(
        "Takeout/bad\rname.jpg"
    )));
    assert!(archive::has_unsafe_path_chars(Path::new(
        "Takeout/bad\0name.jpg"
    )));
    assert!(!archive::has_unsafe_path_chars(Path::new(
        "Takeout/Google Photos/IMG_0001.jpg"
    )));

    assert!(archive::sanitize_tar_path(Path::new("Takeout/evil\n-flag.jpg")).is_none());
    assert!(archive::sanitize_tar_path(Path::new("Takeout/evil\rname.jpg")).is_none());

    assert!(processor::validate_exiftool_args(&[
        "-DateTimeOriginal=2024:01:01 12:00:00".to_string(),
        "-m".to_string(),
        "-execute".to_string(),
    ]));
    assert!(!processor::validate_exiftool_args(&[
        "-ImageDescription=ok\n-overwrite_original".to_string(),
        "-execute".to_string(),
    ]));
    assert!(!processor::validate_exiftool_args(&[
        "path/with\0nul.jpg".to_string(),
    ]));
}

#[test]
fn updater_enforces_trusted_hosts_and_parses_sha256sums() {
    let ok_gh = reqwest::Url::parse(
        "https://github.com/nuweshhh/takeout-studio/releases/download/v0.6.0/app.exe",
    )
    .unwrap();
    let ok_obj =
        reqwest::Url::parse("https://objects.githubusercontent.com/github-production-release/x")
            .unwrap();
    let bad_http = reqwest::Url::parse(
        "http://github.com/nuweshhh/takeout-studio/releases/download/v0.6.0/app.exe",
    )
    .unwrap();
    let bad_host = reqwest::Url::parse("https://evil.example.com/app.exe").unwrap();

    assert!(updater::is_trusted_download_url(&ok_gh));
    assert!(updater::is_trusted_download_url(&ok_obj));
    assert!(!updater::is_trusted_download_url(&bad_http));
    assert!(!updater::is_trusted_download_url(&bad_host));

    let sums = "\
a3f5c8e90123456789abcdef0123456789abcdef0123456789abcdef01234567  Takeout.Studio_0.6.0_x64-setup.exe
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *Takeout Studio_0.6.0_aarch64.dmg
";

    assert_eq!(
        updater::parse_expected_sha256(sums, "Takeout Studio_0.6.0_x64-setup.exe").as_deref(),
        Some("a3f5c8e90123456789abcdef0123456789abcdef0123456789abcdef01234567")
    );
    assert_eq!(
        updater::parse_expected_sha256(sums, "Takeout Studio_0.6.0_aarch64.dmg").as_deref(),
        Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
    );
    assert!(updater::parse_expected_sha256(sums, "missing.deb").is_none());
}

#[test]
fn export_cancel_state_rejects_concurrent_session_and_clears_on_drop() {
    let state = ExportCancelState::default();
    assert!(!state.cancel_active());

    let (token1, guard1) = state.begin_session().expect("First session should start");
    assert!(!token1.is_cancelled());

    // Starting a second session while one is active must fail without replacing token1
    assert!(state.begin_session().is_err());

    // First session remains cancellable after the rejected second start
    assert!(state.cancel_active());
    assert!(token1.is_cancelled());
    drop(guard1);

    // Dropping the session guard clears the active session
    assert!(!state.cancel_active());

    // Starting a new session now succeeds with a fresh, uncancelled token
    let (token2, guard2) = state
        .begin_session()
        .expect("Second session should start after drop");
    assert!(!token2.is_cancelled());
    assert!(token1.is_cancelled());
    drop(guard2);
    assert!(!state.cancel_active());
}

#[test]
fn e2e_exports_mixed_sources_fixes_extensions_hardlinks_albums_and_writes_exif() {
    let temp_dir =
        std::env::temp_dir().join(format!("takeout_studio_e2e_export_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);

    let src_folder = temp_dir.join("Takeout_Part1");
    let photos_dir = src_folder.join("Takeout/Google Photos/Photos from 2023");
    let trash_dir = src_folder.join("Takeout/Google Photos/Trash");
    let zip_path = temp_dir.join("takeout-part2.zip");
    let out_dir = temp_dir.join("Restored_Library");

    fs::create_dir_all(&photos_dir).unwrap();
    fs::create_dir_all(&trash_dir).unwrap();

    let primary_photo = valid_jpeg_bytes(21);
    fs::write(photos_dir.join("IMG_001.jpg"), &primary_photo).unwrap();
    fs::write(
        photos_dir.join("IMG_001.jpg.supplemental-metadata.json"),
        br#"{"photoTakenTime":{"timestamp":"1700000000"},"geoData":{"latitude":22.5726,"longitude":88.3639},"description":"Kolkata sunset","favorited":true}"#,
    )
    .unwrap();

    // PNG disguised as .jpg -> should be renamed to .png during export
    fs::write(photos_dir.join("FAKE_PNG.jpg"), sample_png_bytes()).unwrap();
    fs::write(
        photos_dir.join("FAKE_PNG.jpg.json"),
        br#"{"photoTakenTime":{"timestamp":"1700000000"}}"#,
    )
    .unwrap();

    // 0-byte corrupted file + Trash item -> both skipped
    fs::write(photos_dir.join("BROKEN.jpg"), b"").unwrap();
    fs::write(trash_dir.join("DELETED.jpg"), valid_jpeg_bytes(99)).unwrap();

    // Second source ZIP holds duplicate album copy -> should produce zero-space hardlink
    {
        let opts = SimpleFileOptions::default();
        let mut z = ZipWriter::new(File::create(&zip_path).unwrap());
        z.start_file("Takeout/Google Photos/Trip Album/IMG_001.jpg", opts)
            .unwrap();
        z.write_all(&primary_photo).unwrap();
        z.finish().unwrap();
    }

    let sources = vec![
        src_folder.to_string_lossy().into_owned(),
        zip_path.to_string_lossy().into_owned(),
    ];
    let decisions = default_test_decisions();
    let preflight =
        processor::check_preflight(None, &sources, &out_dir.to_string_lossy(), Some(&decisions));
    assert!(preflight.overlap_error.is_none());

    let sink = RecordingSink::new();
    let cancel = CancelToken::new();

    let report = processor::run_export_with_sink(
        None,
        &sink,
        &cancel,
        &sources,
        &out_dir.to_string_lossy(),
        &decisions,
        false,
    )
    .expect("E2E export should succeed");

    assert!(!report.cancelled);
    assert!(
        report.errors.is_empty(),
        "Unexpected errors: {:?}",
        report.errors
    );
    assert_eq!(report.exported_count, 2);
    assert_eq!(report.hardlinks_created, 1);
    assert_eq!(report.skipped_count, 3);
    assert_eq!(report.resumed_count, 0);

    // 1700000000 UTC in Kolkata (+05:30) = 2023-11-15 -> 2023/11/
    let exported_jpg = out_dir.join("2023/11/IMG_001.jpg");
    let album_link = out_dir.join("Albums/Trip Album/IMG_001.jpg");
    let repaired_png = out_dir.join("2023/11/FAKE_PNG.png");

    assert!(exported_jpg.is_file(), "Primary photo missing in YYYY/MM");
    assert!(album_link.is_file(), "Album hardlink missing");
    assert!(
        repaired_png.is_file(),
        "Wrong extension should be auto-repaired to .png"
    );
    assert!(!out_dir.join("2023/11/FAKE_PNG.jpg").exists());

    // Checkpoint is removed automatically on clean completion
    assert!(!checkpoint::checkpoint_path(&out_dir).exists());

    // Progress sink captured completion
    let events = sink.events.lock().unwrap();
    assert!(events.iter().any(|e| (e.percent - 100.0).abs() < 0.2));

    // When ExifTool is installed/bundled (Windows & macOS CI), verify real EXIF bytes were written
    if preflight.exiftool_available {
        assert!(
            report.metadata_written >= 1,
            "Expected ExifTool to embed metadata when available"
        );
        let written_bytes = fs::read(&exported_jpg).unwrap();
        assert!(
            dates::has_embedded_exif_date_from_bytes(&written_bytes),
            "Exported JPEG should contain embedded EXIF DateTimeOriginal written by ExifTool"
        );
    }

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn e2e_cancel_and_checkpoint_resume_completes_without_duplicates() {
    let temp_dir =
        std::env::temp_dir().join(format!("takeout_studio_e2e_resume_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);

    let src_dir = temp_dir.join("Takeout_Src");
    let photos_dir = src_dir.join("Takeout/Google Photos/Photos from 2023");
    let out_dir = temp_dir.join("Restored_Out");
    fs::create_dir_all(&photos_dir).unwrap();
    fs::create_dir_all(out_dir.join("2023/11")).unwrap();

    let mut file_sizes = Vec::new();
    for i in 1..=4u8 {
        let name = format!("IMG_{:02}.jpg", i);
        let bytes = valid_jpeg_bytes(10 + i);
        file_sizes.push((name.clone(), bytes.len() as u64, bytes.clone()));
        fs::write(photos_dir.join(&name), &bytes).unwrap();
        fs::write(
            photos_dir.join(format!("{}.supplemental-metadata.json", name)),
            br#"{"photoTakenTime":{"timestamp":"1700000000"}}"#,
        )
        .unwrap();
    }

    let sources = vec![src_dir.to_string_lossy().into_owned()];
    let mut decisions = default_test_decisions();
    decisions.timezone_mode = TimezoneMode::Utc;

    // 1. Verify mid-pipeline cancellation exits cleanly with cancelled = true
    let cancel_token = CancelToken::new();
    let cancel_sink =
        RecordingSink::cancelling_on_stage("Extracting & writing metadata", cancel_token.clone());
    let cancelled_report = processor::run_export_with_sink(
        None,
        &cancel_sink,
        &cancel_token,
        &sources,
        &out_dir.to_string_lossy(),
        &decisions,
        false,
    )
    .expect("Cancelled export should return cleanly");
    assert!(cancelled_report.cancelled);

    // 2. Seed a verified checkpoint representing 2 completed files from an interrupted run
    let _ = fs::remove_dir_all(&out_dir);
    fs::create_dir_all(out_dir.join("2023/11")).unwrap();

    let config_hash = checkpoint::compute_config_hash(&decisions, &sources);
    {
        let writer = CheckpointWriter::open_with_seed(&out_dir, &config_hash, &[]).unwrap();
        for (name, size, bytes) in &file_sizes[0..2] {
            let dest = out_dir.join("2023/11").join(name);
            fs::write(&dest, bytes).unwrap();
            let src_tag = photos_dir.join(name).to_string_lossy().replace('\\', "/");
            let key = checkpoint::entry_key(
                &src_tag,
                &PathBuf::from("Takeout/Google Photos/Photos from 2023").join(name),
                *size,
            );
            writer.record(&key, &out_dir, &dest, true, 0).unwrap();
        }
        writer.flush_and_sync().unwrap();
    }

    // Preflight detects the 2 verified files with matching settings
    let preflight =
        processor::check_preflight(None, &sources, &out_dir.to_string_lossy(), Some(&decisions));
    let ckpt = preflight.checkpoint.expect("Checkpoint should be detected");
    assert_eq!(ckpt.completed_count, 2);
    assert!(ckpt.config_matches);

    // 3. Resume export -> skips the 2 completed files, exports only the remaining 2, no `_1` duplicates
    let resume_sink = RecordingSink::new();
    let resume_cancel = CancelToken::new();
    let resumed_report = processor::run_export_with_sink(
        None,
        &resume_sink,
        &resume_cancel,
        &sources,
        &out_dir.to_string_lossy(),
        &decisions,
        true,
    )
    .expect("Resumed export should succeed");

    assert!(!resumed_report.cancelled);
    assert!(resumed_report.errors.is_empty());
    assert_eq!(resumed_report.resumed_count, 2);
    assert_eq!(resumed_report.exported_count, 2);
    assert!(!checkpoint::checkpoint_path(&out_dir).exists());

    for (name, _, _) in &file_sizes {
        assert!(out_dir.join("2023/11").join(name).is_file());
    }
    assert!(!out_dir.join("2023/11/IMG_01_1.jpg").exists());
    assert!(!out_dir.join("2023/11/IMG_02_1.jpg").exists());

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn checkpoint_rejects_traversal_and_absolute_paths() {
    assert!(!checkpoint::is_safe_relative_path(""));
    assert!(!checkpoint::is_safe_relative_path("../outside.jpg"));
    assert!(!checkpoint::is_safe_relative_path("2024/../../outside.jpg"));
    assert!(!checkpoint::is_safe_relative_path("/etc/passwd"));
    assert!(!checkpoint::is_safe_relative_path("2024/bad\nname.jpg"));
    assert!(checkpoint::is_safe_relative_path("2024/11/IMG_001.jpg"));

    let temp_dir = std::env::temp_dir().join(format!(
        "takeout_studio_ckpt_path_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_dir);
    let out_dir = temp_dir.join("out");
    fs::create_dir_all(&out_dir).unwrap();

    // Place a real file outside out_dir and point a tampered checkpoint at it
    let outside_file = temp_dir.join("outside.jpg");
    fs::write(&outside_file, b"secret").unwrap();

    let decisions = default_test_decisions();
    let hash = checkpoint::compute_config_hash(&decisions, &[]);
    let ckpt_content = format!(
        "{{\"type\":\"header\",\"version\":2,\"config_hash\":\"{}\",\"created_unix\":1700000000}}\n\
         {{\"type\":\"done\",\"key\":\"Takeout/outside.jpg::6\",\"dest_rel\":\"../outside.jpg\",\"dest_size\":6,\"metadata_written\":true,\"hardlinks\":0}}\n",
        hash
    );
    fs::write(checkpoint::checkpoint_path(&out_dir), ckpt_content).unwrap();

    assert!(checkpoint::load_valid_checkpoint(&out_dir).is_none());

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn e2e_resume_rejects_mismatched_config_hash() {
    let temp_dir = std::env::temp_dir().join(format!(
        "takeout_studio_resume_mismatch_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_dir);

    let src_dir = temp_dir.join("Takeout_Src");
    let photos_dir = src_dir.join("Takeout/Google Photos/Photos from 2023");
    let out_dir = temp_dir.join("Restored_Out");
    fs::create_dir_all(&photos_dir).unwrap();
    fs::create_dir_all(out_dir.join("2023/11")).unwrap();

    let bytes = valid_jpeg_bytes(55);
    fs::write(photos_dir.join("IMG_01.jpg"), &bytes).unwrap();
    fs::write(
        photos_dir.join("IMG_01.jpg.supplemental-metadata.json"),
        br#"{"photoTakenTime":{"timestamp":"1700000000"}}"#,
    )
    .unwrap();

    let sources = vec![src_dir.to_string_lossy().into_owned()];
    let original_decisions = default_test_decisions();
    let original_hash = checkpoint::compute_config_hash(&original_decisions, &sources);
    {
        let dest = out_dir.join("2023/11/IMG_01.jpg");
        fs::write(&dest, &bytes).unwrap();
        let src_tag = photos_dir
            .join("IMG_01.jpg")
            .to_string_lossy()
            .replace('\\', "/");
        let key = checkpoint::entry_key(
            &src_tag,
            Path::new("Takeout/Google Photos/Photos from 2023/IMG_01.jpg"),
            bytes.len() as u64,
        );
        let writer = CheckpointWriter::open_with_seed(&out_dir, &original_hash, &[]).unwrap();
        writer.record(&key, &out_dir, &dest, true, 0).unwrap();
        writer.flush_and_sync().unwrap();
    }

    // Attempt to resume with a different output_mode -> backend must reject
    let mut changed = original_decisions;
    changed.output_mode = OutputMode::Flat;
    let sink = RecordingSink::new();
    let cancel = CancelToken::new();

    let err = processor::run_export_with_sink(
        None,
        &sink,
        &cancel,
        &sources,
        &out_dir.to_string_lossy(),
        &changed,
        true,
    )
    .expect_err("Backend must reject resume when checkpoint config_hash differs");

    assert!(err.contains("does not match"));

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn e2e_preserves_existing_camera_exif_when_sidecar_is_missing() {
    let temp_dir = std::env::temp_dir().join(format!(
        "takeout_studio_preserve_exif_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_dir);

    let src_dir = temp_dir.join("Takeout_Src");
    let photos_dir = src_dir.join("Takeout/Google Photos/Photos from 2020");
    let out_dir = temp_dir.join("Restored_Out");
    fs::create_dir_all(&photos_dir).unwrap();

    // Photo has embedded EXIF date 2023:11:14 22:13:20, but filename says 20190101 and NO JSON sidecar
    let exif_photo = sample_jpeg_with_exif_datetime();
    fs::write(photos_dir.join("IMG_20190101_000000.jpg"), &exif_photo).unwrap();

    let sources = vec![src_dir.to_string_lossy().into_owned()];
    let mut decisions = default_test_decisions();
    decisions.missing_date_rule = MissingDateRule::ParseFilename;
    decisions.output_mode = OutputMode::YearMonth;

    let sink = RecordingSink::new();
    let cancel = CancelToken::new();
    let report = processor::run_export_with_sink(
        None,
        &sink,
        &cancel,
        &sources,
        &out_dir.to_string_lossy(),
        &decisions,
        false,
    )
    .expect("Export should succeed");

    assert_eq!(report.exported_count, 1);
    // Must be organized under 2023/11 (its real camera EXIF date), not 2019/01 (its filename)
    let exported = out_dir.join("2023/11/IMG_20190101_000000.jpg");
    assert!(
        exported.is_file(),
        "Expected photo to be organized by its preserved camera EXIF date (2023/11)"
    );
    // Original EXIF bytes must remain intact
    let out_bytes = fs::read(&exported).unwrap();
    let emb = dates::read_embedded_exif_from_bytes(&out_bytes).unwrap();
    assert_eq!(emb.datetime.unwrap().year(), 2023);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[cfg(target_os = "macos")]
#[test]
fn stamps_macos_creation_and_modification_timestamps() {
    let temp_file =
        std::env::temp_dir().join(format!("takeout_studio_times_{}.jpg", std::process::id()));
    fs::write(&temp_file, valid_jpeg_bytes(11)).unwrap();

    let target_ts: i64 = 1_609_459_200; // 2021-01-01 00:00:00 UTC
    let resolved = timezone::resolve_utc_timestamp(target_ts, None, "utc").unwrap();
    processor::apply_os_file_times(&temp_file, &resolved);

    let meta = fs::metadata(&temp_file).unwrap();
    let modified = meta
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let created = meta
        .created()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;

    assert_eq!(modified, target_ts);
    assert_eq!(created, target_ts);

    let _ = fs::remove_file(&temp_file);
}

#[test]
fn review_decisions_serde_accepts_valid_enums_and_rejects_invalid_strings() {
    let valid_json = r#"{
        "missingDateRule": "parse_filename",
        "duplicateRule": "keep_first",
        "ambiguousRule": "skip",
        "outputMode": "year_month",
        "albumMode": "hardlink",
        "suspiciousDateRule": "keep_as_is",
        "timezoneMode": "gps_then_local"
    }"#;
    let parsed: ReviewDecisions = serde_json::from_str(valid_json).unwrap();
    assert_eq!(parsed.output_mode, OutputMode::YearMonth);
    assert_eq!(parsed.album_mode, AlbumMode::Hardlink);

    let invalid_json = valid_json.replace("year_month", "invalid_layout");
    assert!(serde_json::from_str::<ReviewDecisions>(&invalid_json).is_err());
}

#[test]
fn output_dir_lock_rejects_concurrent_lock_and_releases_on_drop() {
    let temp_dir =
        std::env::temp_dir().join(format!("takeout_studio_dir_lock_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).unwrap();

    let lock1 = checkpoint::OutputDirLock::acquire(&temp_dir)
        .expect("First output directory lock should succeed");

    // Second concurrent lock on the same directory must fail
    assert!(checkpoint::OutputDirLock::acquire(&temp_dir).is_err());

    // Dropping the first lock releases it and removes the lock file
    drop(lock1);
    let lock2 = checkpoint::OutputDirLock::acquire(&temp_dir)
        .expect("Second lock should succeed after first lock drops");
    drop(lock2);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn checkpoint_requires_dest_size_and_fails_on_missing_file() {
    let temp_dir = std::env::temp_dir().join(format!(
        "takeout_studio_ckpt_size_req_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).unwrap();

    let decisions = default_test_decisions();
    let hash = checkpoint::compute_config_hash(&decisions, &[]);
    let writer = CheckpointWriter::open_with_seed(&temp_dir, &hash, &[]).unwrap();

    // Recording a non-existent destination must return an error instead of writing dest_size: null
    let missing_dest = temp_dir.join("2024/01/missing.jpg");
    assert!(
        writer
            .record("Takeout/missing.jpg::10", &temp_dir, &missing_dest, true, 0)
            .is_err()
    );
    drop(writer);

    // Manually write a checkpoint entry missing dest_size -> loader must reject it
    let existing = temp_dir.join("real.jpg");
    fs::write(&existing, b"hello").unwrap();
    let ckpt_content = format!(
        "{{\"type\":\"header\",\"version\":2,\"config_hash\":\"{}\",\"created_unix\":1700000000}}\n\
         {{\"type\":\"done\",\"key\":\"Takeout/real.jpg::5\",\"dest_rel\":\"real.jpg\",\"metadata_written\":true,\"hardlinks\":0}}\n",
        hash
    );
    fs::write(checkpoint::checkpoint_path(&temp_dir), ckpt_content).unwrap();
    assert!(checkpoint::load_valid_checkpoint(&temp_dir).is_none());

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn e2e_surfaces_album_link_failure_and_does_not_checkpoint_incomplete_job() {
    let temp_dir =
        std::env::temp_dir().join(format!("takeout_studio_album_fail_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);

    let src_dir = temp_dir.join("Takeout_Src");
    let photos_dir = src_dir.join("Takeout/Google Photos/Photos from 2023");
    let album_src_dir = src_dir.join("Takeout/Google Photos/Trip Album");
    let out_dir = temp_dir.join("Restored_Out");
    fs::create_dir_all(&photos_dir).unwrap();
    fs::create_dir_all(&album_src_dir).unwrap();
    fs::create_dir_all(out_dir.join("Albums")).unwrap();

    // Block creation of `Albums/Trip Album` directory by placing a regular file there
    fs::write(out_dir.join("Albums/Trip Album"), b"blocker").unwrap();

    let photo = valid_jpeg_bytes(33);
    fs::write(photos_dir.join("IMG_01.jpg"), &photo).unwrap();
    fs::write(
        photos_dir.join("IMG_01.jpg.supplemental-metadata.json"),
        br#"{"photoTakenTime":{"timestamp":"1700000000"}}"#,
    )
    .unwrap();
    fs::write(album_src_dir.join("IMG_01.jpg"), &photo).unwrap();

    let sources = vec![src_dir.to_string_lossy().into_owned()];
    let mut decisions = default_test_decisions();
    decisions.timezone_mode = TimezoneMode::Utc;

    let sink = RecordingSink::new();
    let cancel = CancelToken::new();
    let report = processor::run_export_with_sink(
        None,
        &sink,
        &cancel,
        &sources,
        &out_dir.to_string_lossy(),
        &decisions,
        false,
    )
    .expect("Export should return report with album error");

    assert_eq!(report.exported_count, 1);
    assert_eq!(report.hardlinks_created, 0);
    assert!(
        !report.errors.is_empty(),
        "Album link creation failure must be surfaced in report.errors"
    );

    // Incomplete job is retained as a partial checkpoint for in-place retry (not completed)
    let ckpt = checkpoint::inspect_checkpoint(&out_dir, &sources, Some(&decisions))
        .expect("Partial checkpoint should be retained for in-place retry");
    assert_eq!(ckpt.completed_count, 0);
    assert_eq!(ckpt.partial_count, 1);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn e2e_surfaces_exiftool_failure_and_does_not_checkpoint_failed_file() {
    let temp_dir =
        std::env::temp_dir().join(format!("takeout_studio_exif_fail_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);

    let src_dir = temp_dir.join("Takeout_Src");
    let photos_dir = src_dir.join("Takeout/Google Photos/Photos from 2023");
    let out_dir = temp_dir.join("Restored_Out");
    fs::create_dir_all(&photos_dir).unwrap();

    // Truncated/corrupted JPEG header: non-empty with valid JPEG magic bytes so ExifTool rejects it
    let broken_jpg = vec![
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01,
    ];
    fs::write(photos_dir.join("CORRUPT.jpg"), &broken_jpg).unwrap();
    fs::write(
        photos_dir.join("CORRUPT.jpg.supplemental-metadata.json"),
        br#"{"photoTakenTime":{"timestamp":"1700000000"}}"#,
    )
    .unwrap();

    let sources = vec![src_dir.to_string_lossy().into_owned()];
    let mut decisions = default_test_decisions();
    decisions.timezone_mode = TimezoneMode::Utc;

    let preflight =
        processor::check_preflight(None, &sources, &out_dir.to_string_lossy(), Some(&decisions));

    if preflight.exiftool_available {
        let sink = RecordingSink::new();
        let cancel = CancelToken::new();
        let report = processor::run_export_with_sink(
            None,
            &sink,
            &cancel,
            &sources,
            &out_dir.to_string_lossy(),
            &decisions,
            false,
        )
        .expect("Export should return report with ExifTool error");

        assert_eq!(report.exported_count, 1);
        assert_eq!(report.metadata_written, 0);
        assert!(
            !report.errors.is_empty(),
            "ExifTool failure on corrupted JPEG must be surfaced in report.errors"
        );

        // Failed metadata job is retained as a partial checkpoint for in-place retry (not completed)
        let ckpt = checkpoint::inspect_checkpoint(&out_dir, &sources, Some(&decisions))
            .expect("Partial checkpoint should be retained for in-place retry");
        assert_eq!(ckpt.completed_count, 0);
        assert_eq!(ckpt.partial_count, 1);
    }

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn c1_skip_albums_and_dedup_never_drops_timeline_copy_in_either_order() {
    let temp_dir =
        std::env::temp_dir().join(format!("takeout_studio_c1_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);

    let photo = valid_jpeg_bytes(61);
    let src_album = temp_dir.join("Src_Album_First");
    let src_year = temp_dir.join("Src_Year_Second");
    let album_dir = src_album.join("Takeout/Google Photos/Holiday");
    let year_dir = src_year.join("Takeout/Google Photos/Photos from 2020");
    fs::create_dir_all(&album_dir).unwrap();
    fs::create_dir_all(&year_dir).unwrap();

    fs::write(album_dir.join("IMG_10.jpg"), &photo).unwrap();
    fs::write(year_dir.join("IMG_10.jpg"), &photo).unwrap();
    fs::write(
        year_dir.join("IMG_10.jpg.supplemental-metadata.json"),
        br#"{"photoTakenTime":{"timestamp":"1700000000"}}"#,
    )
    .unwrap();

    let mut decisions = default_test_decisions();
    decisions.album_mode = AlbumMode::SkipAlbums;
    decisions.duplicate_rule = DuplicateRule::KeepFirst;
    decisions.timezone_mode = TimezoneMode::Utc;

    // Test both source orderings: album-first and year-first
    for (idx, sources) in [
        vec![
            src_album.to_string_lossy().into_owned(),
            src_year.to_string_lossy().into_owned(),
        ],
        vec![
            src_year.to_string_lossy().into_owned(),
            src_album.to_string_lossy().into_owned(),
        ],
    ]
    .into_iter()
    .enumerate()
    {
        let out_dir = temp_dir.join(format!("out_{}", idx));
        let sink = RecordingSink::new();
        let cancel = CancelToken::new();
        let report = processor::run_export_with_sink(
            None,
            &sink,
            &cancel,
            &sources,
            &out_dir.to_string_lossy(),
            &decisions,
            false,
        )
        .expect("Export should succeed");

        assert_eq!(
            report.exported_count, 1,
            "Timeline copy must survive skip_albums + keep_first in order {}",
            idx
        );
        assert!(out_dir.join("2023/11/IMG_10.jpg").is_file());
    }

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn h1_keep_separate_with_keep_first_preserves_album_copy() {
    let temp_dir =
        std::env::temp_dir().join(format!("takeout_studio_h1_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);

    let src_dir = temp_dir.join("Takeout_Src");
    let year_dir = src_dir.join("Takeout/Google Photos/Photos from 2023");
    let album_dir = src_dir.join("Takeout/Google Photos/Vacation");
    let out_dir = temp_dir.join("Out");
    fs::create_dir_all(&year_dir).unwrap();
    fs::create_dir_all(&album_dir).unwrap();

    let photo = valid_jpeg_bytes(62);
    // Exact duplicate inside the same folder (should dedup) + album copy (must be preserved)
    fs::write(year_dir.join("IMG_A.jpg"), &photo).unwrap();
    fs::write(year_dir.join("IMG_A_dup.jpg"), &photo).unwrap();
    fs::write(
        year_dir.join("IMG_A.jpg.supplemental-metadata.json"),
        br#"{"photoTakenTime":{"timestamp":"1700000000"}}"#,
    )
    .unwrap();
    fs::write(album_dir.join("IMG_A.jpg"), &photo).unwrap();

    let sources = vec![src_dir.to_string_lossy().into_owned()];
    let mut decisions = default_test_decisions();
    decisions.album_mode = AlbumMode::KeepSeparate;
    decisions.duplicate_rule = DuplicateRule::KeepFirst;
    decisions.output_mode = OutputMode::YearMonth;
    decisions.timezone_mode = TimezoneMode::Utc;

    let sink = RecordingSink::new();
    let cancel = CancelToken::new();
    let report = processor::run_export_with_sink(
        None,
        &sink,
        &cancel,
        &sources,
        &out_dir.to_string_lossy(),
        &decisions,
        false,
    )
    .expect("Export should succeed");

    assert_eq!(report.exported_count, 2);
    assert_eq!(report.skipped_count, 1);
    assert!(out_dir.join("2023/11/IMG_A.jpg").is_file());
    assert!(out_dir.join("Albums/Vacation/IMG_A.jpg").is_file());

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn h3_retry_after_album_failure_reuses_primary_file_without_duplicates() {
    let temp_dir =
        std::env::temp_dir().join(format!("takeout_studio_h3_retry_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);

    let src_dir = temp_dir.join("Takeout_Src");
    let photos_dir = src_dir.join("Takeout/Google Photos/Photos from 2023");
    let album_src = src_dir.join("Takeout/Google Photos/Trip");
    let out_dir = temp_dir.join("Out");
    fs::create_dir_all(&photos_dir).unwrap();
    fs::create_dir_all(&album_src).unwrap();
    fs::create_dir_all(out_dir.join("Albums")).unwrap();

    // Block album directory on first run
    let blocker = out_dir.join("Albums/Trip");
    fs::write(&blocker, b"block").unwrap();

    let photo = valid_jpeg_bytes(63);
    fs::write(photos_dir.join("IMG_R.jpg"), &photo).unwrap();
    fs::write(
        photos_dir.join("IMG_R.jpg.supplemental-metadata.json"),
        br#"{"photoTakenTime":{"timestamp":"1700000000"}}"#,
    )
    .unwrap();
    fs::write(album_src.join("IMG_R.jpg"), &photo).unwrap();

    let sources = vec![src_dir.to_string_lossy().into_owned()];
    let mut decisions = default_test_decisions();
    decisions.timezone_mode = TimezoneMode::Utc;

    let sink = RecordingSink::new();
    let cancel = CancelToken::new();
    let first = processor::run_export_with_sink(
        None,
        &sink,
        &cancel,
        &sources,
        &out_dir.to_string_lossy(),
        &decisions,
        false,
    )
    .unwrap();
    assert!(!first.errors.is_empty());
    assert!(out_dir.join("2023/11/IMG_R.jpg").is_file());

    // Remove blocker and retry with resume = true
    fs::remove_file(&blocker).unwrap();
    let retry_sink = RecordingSink::new();
    let retry_cancel = CancelToken::new();
    let second = processor::run_export_with_sink(
        None,
        &retry_sink,
        &retry_cancel,
        &sources,
        &out_dir.to_string_lossy(),
        &decisions,
        true,
    )
    .unwrap();

    assert!(
        second.errors.is_empty(),
        "Retry errors: {:?}",
        second.errors
    );
    assert_eq!(second.hardlinks_created, 1);
    assert!(out_dir.join("2023/11/IMG_R.jpg").is_file());
    assert!(
        !out_dir.join("2023/11/IMG_R_1.jpg").exists(),
        "Retry must NOT create _1 duplicate"
    );
    assert!(out_dir.join("Albums/Trip/IMG_R.jpg").is_file());

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn s4_blocks_windows_drive_colons_and_reserved_device_names() {
    assert!(archive::has_unsafe_archive_component(Path::new(
        "Takeout/C:/evil.jpg"
    )));
    assert!(archive::has_unsafe_archive_component(Path::new(
        "Takeout/CON.jpg"
    )));
    assert!(archive::has_unsafe_archive_component(Path::new(
        "Takeout/NUL"
    )));
    assert!(archive::sanitize_tar_path(Path::new("Takeout/C:/evil.jpg")).is_none());
    assert!(archive::sanitize_tar_path(Path::new("Takeout/COM1.txt")).is_none());
    assert!(archive::sanitize_tar_path(Path::new("Takeout/Google Photos/IMG_1.jpg")).is_some());
}

#[test]
fn m4_long_prefix_matcher_does_not_cross_match_unrelated_long_filenames() {
    let dir = PathBuf::from("Takeout/Google Photos/Photos from 2024");
    let mut jsons = HashSet::new();
    let other_json =
        dir.join("very_long_shared_prefix_for_google_takeout_0001_different_ending.jpg.json");
    jsons.insert(other_json);
    let index = matcher::build_json_index(&jsons);

    let media = dir.join("very_long_shared_prefix_for_google_takeout_0001_actual_photo.jpg");
    assert_eq!(
        matcher::match_sidecar_detailed(&media, &jsons, &index),
        DetailedMatch::Missing
    );
}

#[test]
fn updater_verifies_ed25519_signature_and_rejects_tampering() {
    use ed25519_dalek::{Signer, SigningKey};

    let signing_key = SigningKey::from_bytes(&[42u8; 32]);
    let pubkey_hex: String = signing_key
        .verifying_key()
        .to_bytes()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect();

    let payload =
        b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  Takeout_Studio.exe\n";
    let sig_hex: String = signing_key
        .sign(payload)
        .to_bytes()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect();

    assert!(updater::verify_checksums_signature(payload, &sig_hex, &pubkey_hex).is_ok());

    let tampered =
        b"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb  Takeout_Studio.exe\n";
    assert!(updater::verify_checksums_signature(tampered, &sig_hex, &pubkey_hex).is_err());
    assert!(updater::verify_checksums_signature(payload, "deadbeef", &pubkey_hex).is_err());
}
