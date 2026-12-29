use crate::archive;
use crate::dates;
use crate::matcher::{self, DetailedMatch};
use crate::processor;
use crate::scanner;
use crate::timezone;
use crate::updater;
use chrono::{DateTime, Datelike, Timelike};
use flate2::Compression;
use flate2::write::GzEncoder;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::time::UNIX_EPOCH;
use tar::{Builder as TarBuilder, Header as TarHeader};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn sample_jpeg_bytes(seed: u8) -> Vec<u8> {
    let mut data = vec![
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00,
        0x01, 0x00, 0x01, 0x00, 0x00,
    ];
    data.push(seed);
    data.extend_from_slice(&[0xFF, 0xD9]);
    data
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

fn sample_png_bytes() -> Vec<u8> {
    vec![
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R',
    ]
}

fn append_tar_bytes<W: Write>(tar: &mut TarBuilder<W>, path: &str, data: &[u8]) {
    let mut header = TarHeader::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    tar.append_data(&mut header, path, data).unwrap();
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
    let ist = timezone::resolve_utc_timestamp(
        1_700_000_000,
        Some((22.5726, 88.3639)),
        "gps_then_local",
    )
    .unwrap();
    assert_eq!(ist.offset.as_deref(), Some("+05:30"));
    assert_eq!(
        (ist.local_dt.day(), ist.local_dt.hour(), ist.local_dt.minute()),
        (15, 3, 43)
    );

    // Summer in New York (EDT -04:00): 2023-07-15 16:00:00 UTC -> 12:00:00 local
    let ny_summer = timezone::resolve_utc_timestamp(
        1_689_436_800,
        Some((40.7128, -74.0060)),
        "gps_then_local",
    )
    .unwrap();
    assert_eq!(ny_summer.offset.as_deref(), Some("-04:00"));
    assert_eq!(ny_summer.local_dt.hour(), 12);

    // Winter in New York (EST -05:00): 2023-01-15 16:00:00 UTC -> 11:00:00 local
    let ny_winter = timezone::resolve_utc_timestamp(
        1_673_798_400,
        Some((40.7128, -74.0060)),
        "gps_then_local",
    )
    .unwrap();
    assert_eq!(ny_winter.offset.as_deref(), Some("-05:00"));
    assert_eq!(ny_winter.local_dt.hour(), 11);

    // Explicit UTC mode
    let utc = timezone::resolve_utc_timestamp(1_700_000_000, Some((22.5726, 88.3639)), "utc")
        .unwrap();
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
        archive::normalize_logical_path(
            Path::new("Photos from 2023/a.jpg"),
            Some("Google Photos")
        ),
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
    let jpg = sample_jpeg_bytes(1);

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

    let photo_bytes = sample_jpeg_bytes(42);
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
        z1.write_all(&sample_jpeg_bytes(99)).unwrap();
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
    let photo_bytes = sample_jpeg_bytes(77);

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

    // Verify album hardlink helper
    let primary = temp_dir.join("primary.jpg");
    let album_link = temp_dir.join("album_link.jpg");
    fs::write(&primary, &photo_bytes).unwrap();
    processor::create_album_hardlink(&primary, &album_link).unwrap();
    assert_eq!(fs::read(&album_link).unwrap(), photo_bytes);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn checkpoint_recovers_from_truncated_crash_line_size_mismatch_and_config_changes() {
    use crate::checkpoint::{self, CheckpointWriter};
    use crate::models::ReviewDecisions;
    use std::fs::OpenOptions;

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

    let decisions = ReviewDecisions {
        missing_date_rule: "parse_filename".into(),
        duplicate_rule: "keep_first".into(),
        ambiguous_rule: "skip".into(),
        skip_trash: true,
        write_favorites: true,
        write_people_tags: true,
        output_mode: "year_month".into(),
        album_mode: "hardlink".into(),
        fix_wrong_extensions: true,
        skip_corrupted: true,
        suspicious_date_rule: "keep_as_is".into(),
        timezone_mode: "gps_then_local".into(),
    };

    let hash = checkpoint::compute_config_hash(&decisions);
    {
        let writer = CheckpointWriter::open_with_seed(&temp_dir, &hash, &[]).unwrap();
        writer.record("Takeout/IMG_01.jpg::5", &temp_dir, &exported_ok, true, 1);
        writer.record("Takeout/IMG_02.jpg::4", &temp_dir, &deleted_later, true, 0);
        writer.record(
            "Takeout/IMG_03.jpg::21",
            &temp_dir,
            &truncated_later,
            true,
            0,
        );
        writer.flush_and_sync();
    }

    // Simulate a sudden power cut: partial JSON line, one deleted file, and one truncated file
    let mut raw = OpenOptions::new()
        .append(true)
        .open(checkpoint::checkpoint_path(&temp_dir))
        .unwrap();
    raw.write_all(br#"{"type":"done","key":"TRUNCATED"#).unwrap();
    drop(raw);
    fs::remove_file(&deleted_later).unwrap();
    fs::write(&truncated_later, b"cut").unwrap();

    // Only IMG_01.jpg should survive validation (IMG_02 missing, IMG_03 size changed)
    let info = checkpoint::inspect_checkpoint(&temp_dir, Some(&decisions)).unwrap();
    assert_eq!(info.completed_count, 1);
    assert!(info.config_matches);

    // Changing output_mode should flag config_matches = false
    let mut changed = decisions.clone();
    changed.output_mode = "flat".into();
    let info_changed = checkpoint::inspect_checkpoint(&temp_dir, Some(&changed)).unwrap();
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

    let temp_dir = std::env::temp_dir().join(format!(
        "takeout_studio_macos_junk_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_dir);
    let photos_dir = temp_dir.join("Takeout/Google Photos/Photos from 2024");
    fs::create_dir_all(&photos_dir).unwrap();

    fs::write(photos_dir.join("IMG_0001.jpg"), sample_jpeg_bytes(7)).unwrap();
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

    // Same directory -> blocked
    assert!(processor::validate_source_dest_overlap(&[src_str.clone()], &src_str).is_err());

    // Destination inside source (even if not yet created on disk) -> blocked
    assert!(
        processor::validate_source_dest_overlap(
            &[src_str.clone()],
            &nested_dest.to_string_lossy()
        )
        .is_err()
    );

    // Destination is parent of source directory -> blocked
    assert!(
        processor::validate_source_dest_overlap(
            &[src_str.clone()],
            &temp_dir.to_string_lossy()
        )
        .is_err()
    );

    // Separate sibling directory -> allowed
    assert!(
        processor::validate_source_dest_overlap(
            &[src_str],
            &sibling_dest.to_string_lossy()
        )
        .is_ok()
    );

    // Archive file source exporting to sibling or parent folder -> allowed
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
        "https://github.com/nuweshhh/takeout-studio/releases/download/v0.5.3/app.exe",
    )
    .unwrap();
    let ok_obj =
        reqwest::Url::parse("https://objects.githubusercontent.com/github-production-release/x")
            .unwrap();
    let bad_http = reqwest::Url::parse(
        "http://github.com/nuweshhh/takeout-studio/releases/download/v0.5.3/app.exe",
    )
    .unwrap();
    let bad_host = reqwest::Url::parse("https://evil.example.com/app.exe").unwrap();

    assert!(updater::is_trusted_download_url(&ok_gh));
    assert!(updater::is_trusted_download_url(&ok_obj));
    assert!(!updater::is_trusted_download_url(&bad_http));
    assert!(!updater::is_trusted_download_url(&bad_host));

    let sums = "\
a3f5c8e90123456789abcdef0123456789abcdef0123456789abcdef01234567  Takeout.Studio_0.5.3_x64-setup.exe
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *Takeout Studio_0.5.3_aarch64.dmg
";

    assert_eq!(
        updater::parse_expected_sha256(sums, "Takeout Studio_0.5.3_x64-setup.exe").as_deref(),
        Some("a3f5c8e90123456789abcdef0123456789abcdef0123456789abcdef01234567")
    );
    assert_eq!(
        updater::parse_expected_sha256(sums, "Takeout Studio_0.5.3_aarch64.dmg").as_deref(),
        Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
    );
    assert!(updater::parse_expected_sha256(sums, "missing.deb").is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn stamps_macos_creation_and_modification_timestamps() {
    let temp_file = std::env::temp_dir().join(format!(
        "takeout_studio_times_{}.jpg",
        std::process::id()
    ));
    fs::write(&temp_file, sample_jpeg_bytes(11)).unwrap();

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