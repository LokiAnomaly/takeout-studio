use crate::archive;
use crate::dates;
use crate::matcher::{self, DetailedMatch};
use crate::scanner;
use chrono::{DateTime, Datelike};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn sample_jpeg_bytes(seed: u8) -> Vec<u8> {
    let mut data = vec![
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00,
        0x00, 0x01, 0x00, 0x01, 0x00, 0x00,
    ];
    data.push(seed);
    data.extend_from_slice(&[0xFF, 0xD9]);
    data
}

/// Minimal valid JPEG containing an EXIF IFD0 DateTime = "2023:11:14 22:13:20" (Unix 1700000000).
fn sample_jpeg_with_exif_datetime() -> Vec<u8> {
    let mut bytes = vec![
        0xFF, 0xD8, // SOI
        0xFF, 0xE1, // APP1
        0x00, 0x36, // Length = 54 (2 + 6 + 46)
        b'E', b'x', b'i', b'f', 0x00, 0x00, // Exif\0\0
        b'M', b'M', // Big-endian TIFF
        0x00, 0x2A, // Magic 42
        0x00, 0x00, 0x00, 0x08, // IFD0 offset = 8
        0x00, 0x01, // 1 IFD entry
        0x01, 0x32, // Tag::DateTime (0x0132)
        0x00, 0x02, // ASCII
        0x00, 0x00, 0x00, 0x14, // Count = 20
        0x00, 0x00, 0x00, 0x1A, // Value offset = 26
        0x00, 0x00, 0x00, 0x00, // Next IFD = 0
    ];
    bytes.extend_from_slice(b"2023:11:14 22:13:20\0");
    bytes.extend_from_slice(&[0xFF, 0xD9]); // EOI
    bytes
}

fn sample_png_bytes() -> Vec<u8> {
    vec![
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
        b'D', b'R',
    ]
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

    // Exact match without GPS -> safe to skip ExifTool
    assert!(dates::embedded_exif_matches(&jpg, matching_ts, None));
    // Different timestamp -> must run ExifTool
    assert!(!dates::embedded_exif_matches(&jpg, different_ts, None));
    // Target has GPS not present in EXIF -> must run ExifTool
    assert!(!dates::embedded_exif_matches(
        &jpg,
        matching_ts,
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
    let temp_dir = std::env::temp_dir().join(format!(
        "takeout_studio_test_{}",
        std::process::id()
    ));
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
    assert_eq!(summary.photos_found, 4);
    assert_eq!(summary.trash_files_found, 1);
    assert_eq!(summary.ready_to_process, 2);
    assert_eq!(summary.possible_duplicates, 1);
    assert_eq!(summary.corrupted_files_found, 1);
    assert_eq!(summary.wrong_extensions_found, 1);
    assert_eq!(summary.suspicious_dates_found, 1);

    let _ = fs::remove_dir_all(&temp_dir);
}