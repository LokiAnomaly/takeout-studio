<div align="center">
  <img src="src-tauri/icons/128x128.png" alt="Takeout Studio icon" width="88" height="88" />
  <h1>Takeout Studio</h1>
  <p><strong>A local-first Windows desktop utility for restoring, auditing, deduplicating, and exporting Google Photos Takeout archives—straight from multiple folders, <code>.zip</code>, or <code>.tgz</code> / <code>.tar.gz</code> archives.</strong></p>

  <p>
    <img src="https://img.shields.io/badge/version-0.4.0-111111?style=flat-square" alt="Version 0.4.0" />
    <img src="https://img.shields.io/badge/platform-Windows%20x64-111111?style=flat-square" alt="Windows x64" />
    <img src="https://img.shields.io/badge/built%20with-Tauri%20v2%20%2B%20Rust-111111?style=flat-square" alt="Tauri v2 + Rust" />
    <img src="https://img.shields.io/badge/processing-100%25%20Offline-111111?style=flat-square" alt="100% Offline" />
    <img src="https://img.shields.io/badge/License-MIT-111111?style=flat-square" alt="MIT License" />
    <a href="https://github.com/nuweshhh/takeout-studio/actions/workflows/ci.yml">
      <img src="https://img.shields.io/github/actions/workflow/status/nuweshhh/takeout-studio/ci.yml?branch=main&style=flat-square&label=CI" alt="CI" />
    </a>
  </p>

  <p>
    <a href="https://github.com/nuweshhh/takeout-studio/releases/latest"><strong>Download Latest Release (Windows x64)</strong></a>
  </p>
</div>

---

Takeout Studio indexes one or more extracted Google Photos Takeout folders, `takeout-*.zip` parts, or `.tgz` / `.tar.gz` archives directly without manual extraction, pairs media files with their detached `.json` sidecars across source boundaries, converts UTC timestamps to local capture times offline using GPS-to-IANA timezone lookup, audits file health (wrong extensions, 0-byte/unreadable files, suspicious dates), removes exact byte-level duplicates via `BLAKE3`, and exports a clean library—with optional zero-bloat NTFS album hardlinks—through a disk-aware parallel ExifTool pool.

![Takeout Studio Overview Dashboard](docs/screenshots/overview.png)
*Overview dashboard summarizing scanned photos, videos, ready-to-process counts, source mode, and all 6 audit categories before export.*

---

## Table of Contents

- [Why Takeout Studio?](#why-takeout-studio)
- [Features](#features)
- [Workflow at a Glance](#workflow-at-a-glance)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Technology Stack](#technology-stack)
- [Architecture](#architecture)
- [Project Structure](#project-structure)
- [Development Setup & Testing](#development-setup--testing)
- [Privacy and Data Safety](#privacy-and-data-safety)
- [Supported Formats and Limitations](#supported-formats-and-limitations)
- [Troubleshooting and FAQ](#troubleshooting-and-faq)
- [Contributing](#contributing)
- [License and Acknowledgements](#license-and-acknowledgements)

---

## Why Takeout Studio?

Most Google Takeout fixers are either terminal scripts that mutate files in place or paid closed-source utilities. Takeout Studio is built around **zero-friction archives, accuracy, speed, and safety**:

| Takeout Challenge | What Happens by Default | How Takeout Studio Handles It |
| :--- | :--- | :--- |
| **Multi-folder, `.zip` & `.tgz` exports** | Photos in one part or folder (`Takeout 1`, `takeout-001.zip`, `takeout-001.tgz`) often have their `.json` sidecar in another, forcing manual merging and extra disk space. | Normalizes logical paths across multiple folders, `.zip`, and `.tgz` / `.tar.gz` archives (`archive.rs`) for cross-source sidecar matching and direct single-pass streaming export. |
| **UTC vs. local timezone shift** | Google Takeout stores UTC Unix timestamps, while EXIF viewers treat `DateTimeOriginal` as local camera time—shifting capture times by hours. | Runs an embedded offline GPS-to-IANA lookup (`tzf-rs` + `chrono-tz`) with historical DST, writing local time + EXIF 2.31 `OffsetTimeOriginal` for photos and `Keys:CreationDate` for QuickTime videos. |
| **Truncated, modern & BOM sidecars** | Google uses `.supplemental-metadata.json` with ~46-char truncation (`.suppl.json`, `.supplemental-met.json`), `(1)` swaps, localized `-edited` suffixes, unpaired Live Photos, and Windows-edited files may include a UTF-8 BOM. | Runs a 5-pass UTF-8-safe fuzzy matcher (`matcher.rs`) with BOM stripping covering truncations, duplicate counter swaps, localized edited copies, and Live Photo siblings. |
| **Broken file extensions** | Messaging apps and Takeout sometimes save PNG, WebP, or HEIC images as `.jpg` (or MP4 as `.mov`), causing ExifTool to reject metadata writes. | Inspects binary magic bytes (`infer`) during scan and export, automatically renaming exported copies to their true extension before ExifTool runs. |
| **Null Island GPS & broken video dates** | Blindly copying `0.0, 0.0` JSON coordinates stamps locationless photos in the ocean; standard EXIF tags do not update QuickTime players or Windows Date Created. | Parses JSON natively in Rust (`serde_json`), guards against `0.0, 0.0`, writes UTC QuickTime video atoms + local `Keys:CreationDate` + `Keys:GPSCoordinates`, and stamps Windows file times natively in Rust from the true UTC instant. |
| **Album duplicates & disk bloat** | Album photos are exported twice (`Photos from YYYY` + album folder), doubling disk usage if kept alongside a timeline, and deleted items remain in `Trash`/`Bin`. | Runs 3-stage parallel `BLAKE3` deduplication (`dedup.rs`), supports **NTFS album hardlinks** (zero extra space on NTFS; copy fallback on FAT32/exFAT), and filters localized `Trash`/`Bin` folders. |
| **Slow exports & data-loss risk** | Copy-then-rewrite pipelines double disk writes and antivirus scans, while in-place scripts risk corrupting originals or stamping `1970`/`2099` dates. | Uses single-pass `exiftool -o` on folders, Smart EXIF Skip, buffered 256 KB ZIP/`.tgz` streaming, strictly read-only sources, pre-flight disk checks, a mandatory Review gate, and graceful Cancel. |

---

## Features

- **Multi-Folder, `.zip` & `.tgz` / `.tar.gz` Direct Streaming (`archive.rs`)**
  - Combine multiple extracted folders (`Takeout`, `Takeout 2`, `Takeout 3`), `.zip` parts, and `.tgz` / `.tar.gz` archives in a single scan—no manual merging or temp-folder extraction.
  - Canonical path normalization (`Takeout/Google Photos/...`) pairs media and JSON sidecars seamlessly across mixed source types.
  - Per-thread 256 KB buffered `ZipArchive` caching (`ZipCache`) via direct `by_index` lookup prevents double decompression and file-handle leaks.
  - Single-pass sequential `.tgz` / `.tar.gz` streaming with tar-slip sanitization, inline header/magic-byte auditing, JSON sidecar preloading (2 MB cap per sidecar), and a bounded `Condvar` queue handing extracted media straight to the ExifTool worker pool.
- **Offline GPS Timezone Engine (`timezone.rs`)**
  - Uses an embedded `tzf-rs` dataset (`bundled`, protobuf-free) and `chrono-tz` to resolve `(latitude, longitude)` into historical DST-aware IANA timezones completely offline.
  - Configurable modes in **Review**: **GPS → Local fallback** *(default)*, **System local timezone**, or **Keep raw UTC (`+00:00`)**.
  - **Photos:** Writes local wall-clock time to `DateTimeOriginal` / `CreateDate` / `ModifyDate` plus EXIF 2.31 `OffsetTimeOriginal` / `OffsetTimeDigitized` / `OffsetTime`.
  - **QuickTime Videos (`.mp4`, `.mov`, `.m4v`, `.3gp`):** Stores UTC in `QuickTime:CreateDate` / `ModifyDate` / `TrackCreateDate` / `MediaCreateDate` per spec and local time with offset in `Keys:CreationDate`.
  - **Windows File Times:** Stamped natively from the true UTC instant via `FileTimesExt::set_created` / `FileTimes::set_modified` to avoid double-offset shifts.
- **Next-Gen Fuzzy Sidecar Matcher & BOM Tolerance (`matcher.rs`, `dates.rs`, `processor.rs`)**
  - Handles `.json`, `.supplemental-metadata.json`, mid-word truncations (`.suppl.json`, `.supplemental-met.json`, etc.), `(N)` duplicate counter swaps, localized `-edited`/`-EFFECTS` inheritance (`-bearbeitet`, `-modifié`, `-editado`, `-edytowano`, etc.), Live Photo `.MP4`/`.MOV` → `.HEIC`/`.JPG` pairing, and localized `Trash`/`Bin` detection.
  - Strips leading UTF-8 BOMs (`\u{feff}`) so JSON sidecars saved or edited by Windows tools parse cleanly.
- **Archive Health Audit & Magic-Byte Repair (`archive.rs`, `dates.rs`)**
  - **Wrong Extension Auto-Fixer:** Detects `PNG`/`WebP`/`HEIC`-as-`.JPG` and `MP4`-as-`.MOV` via `infer` magic bytes and renames exported copies before ExifTool writes metadata.
  - **Corrupted & Suspicious Date Audit:** Flags 0-byte/unreadable files and impossible timestamps (`1970` Unix epoch or future years) in Overview and Review with configurable fallback rules.
  - **Existing Camera EXIF Check:** Reads embedded EXIF headers and `OffsetTimeOriginal` (`0x9011`) in pure Rust (`kamadak-exif`) to identify missing-JSON photos that already contain valid camera dates.
  - **Wired Date Fallbacks:** Recovers local capture dates from `IMG_`, `PXL_`, `VID_`, `Screenshot_`, and WhatsApp filenames or parent `Photos from YYYY` folders without mis-shifting them through UTC offsets.
- **High-Throughput Metadata Engine & Smart EXIF Skip (`processor.rs`)**
  - **Single-Pass Folder Exports (`exiftool -o <dest>`):** Eliminates redundant copy-then-rewrite passes on disk folders (with automatic `fs::copy` fallback if ExifTool skips an unsupported format or an extension rename is needed).
  - **Smart EXIF Skip:** Skips ExifTool when embedded EXIF date, offset (if requested), and GPS already match Takeout metadata and no description/favorites/people tags need writing—stamping OS file times natively in Rust.
  - **Disk-Aware Worker Scaling:** Uses `sysinfo::DiskKind` to auto-scale `2–8` persistent `exiftool -stay_open True` workers with Largest-First (LPT) scheduling on SSD/NVMe, or throttle to `2` sequential workers on HDDs to prevent seek thrashing.
  - Native `serde_json` parsing with Null Island (`0.0, 0.0`) GPS guard, directory creation caching, optional Favorites (`XMP:Rating=5`) and People tags (`XMP:Subject`), and silent execution (`CREATE_NO_WINDOW`).
- **Output Organization, Album Hardlinks & Live Telemetry (`processor.rs`, `ProcessExportScreen.tsx`)**
  - **Folder Layouts:** Preserve Takeout folders, organize chronologically by `YYYY/MM` (+ `Unknown Date/`), or Flat export with collision-safe `_1`, `_2` renaming.
  - **Album Handling:** *Keep albums separate*, ***Link albums (0 extra space)*** (exports each file once into the timeline, writes EXIF first, then creates NTFS hardlinks in `Albums/<Name>/` with automatic copy fallback on FAT32/exFAT), *Merge into timeline*, or *Skip album folders*.
  - **Work-Weighted Telemetry:** Combines file size with a 1.5 MB per-file overhead model for steady percentages and realistic ETAs across mixed photo/video archives (with an `Estimating...` warmup), 250 ms throttled emits, and a 4-column `tabular-nums` telemetry card displaying **Files**, **Data**, **Speed (`MB/s` + `files/s`)**, and **Remaining**, plus graceful **Cancel**.
- **Desktop Experience & In-App Updates (`updater.rs`)**
  - 5-stage guided workflow with removable source chips, clickable file-list badges, downloadable `takeout-studio-report.json` audit logs (including `hardlinksCreated`), and a **Start new archive** reset action.
  - Built-in GitHub Releases updater with auto-check toggle, manual check button, and formatted Markdown changelog modal.
  - Frameless custom Windows titlebar and 4 themes (**Monochrome**, **Warm Stone**, **Soft Clay**, **Ash Sage**) with Light/Dark mode.

---

## Workflow at a Glance

Takeout Studio enforces a strict separation between **read-only analysis** and **file execution** across five stages:

```mermaid
flowchart LR
    A["1. Import<br/>Select folder(s), .zip,<br/>or .tgz / .tar.gz"] --> B["2. Analyze<br/>Cross-source index, fuzzy match,<br/>magic-byte & BLAKE3 audit"]
    B --> C["Overview<br/>Inspect totals, source mode<br/>& 6 audit categories"]
    C --> D["3. Review<br/>Timezone mode, file lists<br/>& approval gate"]
    D --> E["4. Process & Export<br/>Disk-aware ExifTool pool,<br/>hardlinks & live telemetry"]
    E --> F["5. Verify & Reports<br/>Counts, hardlinks, error log<br/>& open output folder"]
```

| 1. Import | 2. Analyze |
| :---: | :---: |
| ![Import](docs/screenshots/import.png) | ![Analyze](docs/screenshots/analysed.png) |
| *Add extracted folder(s), `.zip`, or `.tgz` / `.tar.gz` archives* | *Cross-source scan, magic-byte audit & BLAKE3 dedup* |

| 3. Review | 4. Process & Export |
| :---: | :---: |
| ![Review](docs/screenshots/review.png) | ![Export](docs/screenshots/export.png) |
| *Configure timezone conversion, flagged files & audit rules* | *Output layout, album hardlinks, live telemetry & Cancel* |

![Reports](docs/screenshots/reports.png)
*5. Verify results, album hardlink counts, and per-file errors, save `takeout-studio-report.json`, open Explorer, or start a new archive.*

---

## Installation

### Supported Operating Systems

- **Windows 10 / Windows 11 (64-bit / x64)** — Primary target platform.
- *macOS and Linux are not currently supported* (the backend uses Windows `explorer` commands, `FileTimesExt`, and `CREATE_NO_WINDOW` process flags).

### Installing from GitHub Releases

Download the latest Windows installer from [GitHub Releases](https://github.com/nuweshhh/takeout-studio/releases/latest):

- **NSIS Installer (Recommended):** `Takeout Studio_0.4.0_x64-setup.exe`
- **MSI Package:** `Takeout Studio_0.4.0_x64_en-US.msi`

> **Note:** On first run, Windows Defender SmartScreen may display a warning because the installer is not yet code-signed. Click **More info → Run anyway** to proceed.

### ExifTool Dependency

Release installers bundle ExifTool automatically. At runtime, Takeout Studio resolves ExifTool in this order:

1. `<install-dir>/resources/exiftool.exe` (bundled in release builds)
2. `<install-dir>/exiftool.exe`
3. `exiftool` on your system `PATH`

### Uninstallation

Uninstall **Takeout Studio** via **Windows Settings → Apps → Installed apps**. Uninstalling never touches your source Takeout archives or exported photo libraries.

---

## Getting Started

1. **Launch Takeout Studio** and click **Import & Analyze** in the left sidebar.
2. Click **Add folder(s)** to pick one or more extracted Takeout folders (e.g. `Takeout`, `Takeout 2`) and/or **Add .zip / .tgz** to select multi-part `.zip` or `.tgz` / `.tar.gz` archives, then click **Analyze archive**.
3. Click **Continue to Overview** to inspect totals, detected source mode, and all 6 audit categories.
4. Click **Continue to Review**, select your **Timestamp timezone conversion** mode (`GPS → Local fallback`, `System local`, or `UTC`), inspect any flagged file lists, configure resolution and file-health rules, and click **Approve decisions & continue**.
5. On **Process & Export**, choose a separate destination folder, pick your **Folder structure** (`Preserve`, `YYYY/MM`, or `Flat`) and **Album handling** (including **Link albums (0 extra space)**), verify pre-flight checks, and click **Start processing**.
6. Click **Continue to Reports** to review totals and album hardlink counts, download `takeout-studio-report.json`, open the destination in Explorer, or click **Start new archive** to process another export.

---

## Technology Stack

| Layer | Technology | Role |
| :--- | :--- | :--- |
| **Desktop Framework** | [Tauri v2](https://v2.tauri.app/) | Native Windows shell, IPC bridge, dialog plugin, and NSIS/MSI bundling |
| **Frontend** | React, TypeScript, Vite | Component UI, strict typing, and fast dev/production bundling |
| **Styling & Icons** | Tailwind CSS v4, `lucide-react` | Liquid Glass surface tokens, 4 themes, light/dark modes, and iconography |
| **State Management** | Zustand (`useWorkspaceStore`) | Tracks navigation, scan summaries, review/timezone rules, output modes, reports, and updater state |
| **Backend** | Rust (`src-tauri`) | Virtual multi-source indexing, parallel scanning, hashing, timezone conversion, and worker pool orchestration |
| **Core Crates** | `tzf-rs`, `chrono-tz`, `flate2`, `tar`, `zip`, `infer`, `jwalk`, `blake3`, `rayon`, `kamadak-exif`, `chrono`, `regex`, `sysinfo`, `reqwest`, `semver` | Offline GPS-to-IANA lookup, `.tgz`/`.tar.gz` & `.zip` streaming, magic-byte detection, parallel I/O, cryptographic dedup, EXIF header/offset checks, date parsing, disk-kind/space checks, and GitHub update checks |
| **Metadata Engine** | [ExifTool](https://exiftool.org/) | Disk-aware parallel persistent `-stay_open` workers for writing EXIF, QuickTime, GPS, offset, and XMP tags |

---

## Architecture

Takeout Studio cleanly separates presentation (React/TypeScript in the WebView) from archive I/O, timezone math, and metadata execution (Rust backend).

```mermaid
flowchart TB
    subgraph Frontend["Frontend (React + TypeScript + Tailwind v4)"]
        UI["Screens & Shell<br/>Overview · Import · Review · Process · Reports · Settings · UpdateModal"]
        Store["Zustand Store<br/>scanSummary · decisions · processReport · updateInfo · theme"]
        UI <--> Store
    end

    subgraph IPC["Tauri v2 IPC Bridge"]
        Cmds["Commands:<br/>scan_takeout · check_preflight · start_export · cancel_export<br/>check_for_update · install_update · open_folder · open_url"]
        Events["Events:<br/>process-progress (current, total, bytesProcessed, totalBytes,<br/>percent, filesPerSec, mbPerSec, etaSeconds)"]
    end

    subgraph Backend["Rust Core (src-tauri/src)"]
        Archive["archive.rs<br/>Multi-folder / ZIP / TGZ virtual layer + infer magic bytes"]
        Scanner["scanner.rs<br/>Parallel audit, source modes & TGZ single-pass preload"]
        Matcher["matcher.rs<br/>5-pass UTF-8-safe fuzzy JSON matcher"]
        Dates["dates.rs<br/>kamadak-exif (+ OffsetTimeOriginal) · regex · BOM strip"]
        Timezone["timezone.rs<br/>Offline GPS → IANA + DST (tzf-rs + chrono-tz)"]
        Dedup["dedup.rs<br/>3-stage BLAKE3 dedup & canonical album groups"]
        Processor["processor.rs<br/>sysinfo disk scaling · exiftool -o · Smart EXIF Skip<br/>TGZ Condvar queue · album hardlinks · cancel"]
        Updater["updater.rs<br/>GitHub Releases semver check & installer launch"]
    end

    Exif["Parallel ExifTool Pool (2–8 SSD / 2 HDD)<br/>exiftool -stay_open True -charset utf8 -@ -"]

    UI -->|invoke| Cmds
    Cmds --> Scanner
    Cmds --> Processor
    Cmds --> Updater
    Scanner --> Archive
    Scanner --> Matcher
    Scanner --> Dates
    Scanner --> Dedup
    Processor --> Archive
    Processor --> Matcher
    Processor --> Dates
    Processor --> Timezone
    Processor --> Dedup
    Processor -->|stdin| Exif
    Exif -->|stdout| Processor
    Processor -->|emit| Events
    Events --> UI
```

### Key Architectural Boundaries

- **Frontend responsibilities:** Workflow navigation, multi-source picking, theme/mode switching, displaying scan metrics and flagged file lists, capturing timezone/review/album rules, rendering work-weighted live telemetry, and presenting the changelog modal. The frontend never accesses the filesystem directly.
- **Backend responsibilities:** Canonical path normalization across folders, `.zip`, and `.tgz` archives, single-pass `.tgz` streaming via bounded `Condvar` handoff, cross-source sidecar matching with BOM stripping, offline GPS-to-IANA timezone resolution, 3-stage `BLAKE3` deduplication and duplicate-group election, Smart EXIF Skip, native Windows file timestamps, post-write album hardlinking, disk-aware ExifTool pool orchestration with graceful cancellation, and GitHub Release update checks.
- **IPC contracts:**
  - `scan_takeout({ path?, paths? })` → Returns `ScanSummary` (counts, sizes, `sourceMode`, and all flagged file lists).
  - `check_preflight({ outputPath })` → Returns `PreflightInfo` (`availableBytes`, `exiftoolAvailable`).
  - `start_export({ sourcePath?, sourcePaths?, outputPath, decisions })` → Streams throttled `process-progress` events (`bytesProcessed`, `totalBytes`, `percent`, `filesPerSec`, `mbPerSec`, `etaSeconds`) and returns `ProcessReport` (including `hardlinksCreated`).
  - `cancel_export()` → Signals `AtomicBool` cancellation so reader threads and ExifTool workers shut down cleanly.
  - `check_for_update()` / `install_update({ downloadUrl })` → Queries GitHub Releases API, compares `semver`, downloads the Windows installer to `%TEMP%`, launches it, and exits cleanly.

---

## Project Structure

```text
takeout-studio/
├── .github/
│   └── workflows/
│       └── ci.yml                  # Windows CI: npm build + cargo test
├── docs/
│   └── screenshots/                # README application screenshots
├── public/
│   └── icon.png                    # Titlebar icon asset
├── src/
│   ├── components/
│   │   ├── shell/
│   │   │   ├── Titlebar.tsx        # Frameless custom window titlebar
│   │   │   ├── Sidebar.tsx         # Navigation, theme swatches, mode toggle
│   │   │   └── WorkflowStepper.tsx # 5-stage progress bar
│   │   └── UpdateModal.tsx         # Formatted Markdown changelog & installer modal
│   ├── screens/
│   │   ├── OverviewScreen.tsx      # Archive summary, source mode & 6 audit categories
│   │   ├── ImportAnalyzeScreen.tsx # Multi-folder & .zip/.tgz picker with source chips
│   │   ├── ReviewScreen.tsx        # Timezone mode, resolution rules & file inspection
│   │   ├── ProcessExportScreen.tsx # Destination, layouts, hardlinks, 4-col telemetry & Cancel
│   │   ├── ReportsScreen.tsx       # Verification summary, hardlinks, JSON log & reset
│   │   └── SettingsScreen.tsx      # Themes, App Updates, privacy guarantees & about
│   ├── store/
│   │   └── useWorkspaceStore.ts    # Zustand workspace & review state
│   └── App.tsx                     # Shell layout, startup update check, screen routing
├── src-tauri/
│   ├── icons/                      # Generated Windows .ico and .png app icons
│   ├── resources/                  # Bundled exiftool.exe, exiftool_files/ & notices
│   ├── src/
│   │   ├── lib.rs                  # Tauri command registration & app entry
│   │   ├── models.rs               # Shared Serde structs for IPC payloads
│   │   ├── archive.rs              # Multi-folder / ZIP / TGZ layer, path normalization & infer
│   │   ├── scanner.rs              # Parallel archive scanner & health auditor
│   │   ├── matcher.rs              # 5-pass fuzzy JSON sidecar matcher & Trash detection
│   │   ├── dates.rs                # kamadak-exif (+ OffsetTimeOriginal), regex & BOM strip
│   │   ├── timezone.rs             # Offline GPS-to-IANA + DST lookup (tzf-rs + chrono-tz)
│   │   ├── dedup.rs                # 3-stage BLAKE3 dedup & canonical album group selection
│   │   ├── processor.rs            # Disk-aware export, exiftool -o, TGZ queue & hardlinks
│   │   ├── updater.rs              # GitHub Releases semver updater
│   │   └── tests.rs                # Unit, timezone DST, ZIP, TGZ & hardlink tests
│   ├── Cargo.toml                  # Rust dependencies
│   └── tauri.conf.json             # Tauri window, bundle, icon & resource config
├── .gitattributes                  # Linguist rules for vendored ExifTool resources
├── LICENSE                         # MIT License
├── package.json                    # Frontend scripts & dependencies
└── README.md
```

---

## Development Setup & Testing

### Prerequisites

- **Node.js** (LTS) and **npm**
- **Rust toolchain** (`rustup`, `cargo`)
- **Microsoft C++ Build Tools** and **WebView2** (required by Tauri v2 on Windows)
- **ExifTool** (optional for dev, required to test EXIF writes): place `exiftool.exe` and `exiftool_files/` inside `src-tauri/resources/` or on your system `PATH`.

### Commands

```powershell
# 1. Clone and install frontend dependencies
git clone [https://github.com/nuweshhh/takeout-studio.git](https://github.com/nuweshhh/takeout-studio.git)
cd takeout-studio
npm install

# 2. Run Rust unit, timezone DST, multi-ZIP, TGZ & hardlink tests (9 tests)
cargo test --manifest-path src-tauri/Cargo.toml

# 3. Run in development mode (hot-reloading frontend + Rust backend)
npm run tauri dev

# 4. Build standalone Windows NSIS (.exe) and MSI (.msi) installers
npm run tauri build
```

Every push and pull request to `main` automatically runs `npm run build` and `cargo test` on `windows-latest` via [`.github/workflows/ci.yml`](.github/workflows/ci.yml).

---

## Privacy and Data Safety

- **100% Local Media & Timezone Processing:** All archive indexing, hashing, extraction, file copying, GPS-to-timezone lookup (`tzf-rs` embedded dataset), and ExifTool metadata writing happen locally on your machine. No photos, videos, coordinates, or metadata ever leave your PC.
- **No Telemetry:** Takeout Studio includes zero analytics or crash-reporting services. The only optional network request is checking the public GitHub Releases API for newer app versions (toggleable in **Settings → App Updates**).
- **Read-Only Sources & Path-Traversal Guards:** Your original Takeout folders, `.zip`, and `.tgz` archives are never modified, renamed, or deleted. Both ZIP Slip (`enclosed_name`) and Tar Slip (`sanitize_tar_path`) entries are rejected automatically.
- **Pre-Flight Disk Space Check:** Compares required archive bytes against available space on the target drive before export starts.
- **Graceful Cancellation & Error Isolation:** Clicking **Cancel** stops active reader threads and workers cleanly and shuts down ExifTool processes; per-file errors are isolated and logged in `ProcessReport` without crashing the run.
- **Scoped ExifTool Writes:** Folder exports read sources via `exiftool -o <dest>` without modifying the original; `-overwrite_original` runs **only on newly extracted or copied files inside your destination folder**.

---

## Supported Formats and Limitations

### Supported Inputs & Extensions

| Category | Supported Formats |
| :--- | :--- |
| **Sources** | One or more extracted Takeout folders, `.zip` archives, `.tgz` / `.tar.gz` archives, or any mixed combination |
| **Images** | `.jpg`, `.jpeg`, `.png`, `.heic`, `.heif`, `.webp`, `.gif`, `.bmp`, `.tif`, `.tiff`, `.dng`, `.raw` |
| **Videos** | `.mp4`, `.mov`, `.m4v`, `.mkv`, `.avi`, `.webm`, `.3gp`, `.mts`, `.wmv` |
| **Metadata** | `.json` (including `.supplemental-metadata.json`, truncated variants, and UTF-8 BOM files) |

### Metadata Fields Written (via ExifTool & Native Rust)

- **Photos:** Local wall-clock `DateTimeOriginal`, `CreateDate`, `ModifyDate`; EXIF 2.31 `OffsetTimeOriginal`, `OffsetTimeDigitized`, `OffsetTime`; `FileCreateDate`, `FileModifyDate`; `GPSLatitude`/`GPSLatitudeRef`, `GPSLongitude`/`GPSLongitudeRef` (with `0.0, 0.0` Null Island guard); `ImageDescription`, `XMP:Description`; optional `XMP:Rating=5` (Favorites) and `XMP:Subject` (People tags).
- **Videos (`.mp4`, `.mov`, `.m4v`, `.3gp`):** UTC `QuickTime:CreateDate`, `QuickTime:ModifyDate`, `TrackCreateDate`, `MediaCreateDate` (per QuickTime spec); local-with-offset `Keys:CreationDate`; `FileCreateDate`, `FileModifyDate`; and `Keys:GPSCoordinates`.
- **Smart EXIF Skip / Fallback:** Stamps Windows `FileCreateDate` and `FileModifyDate` natively in Rust from the true UTC Unix instant.

### Known Limitations

- **Windows x64 only:** macOS and Linux builds are not currently supported.
- **Container format constraints:** ExifTool's ability to embed specific EXIF/GPS/offset tags varies by container format (for example, `.gif` or `.webm` do not support all standard EXIF tags).
- **Hardlink filesystem support:** Zero-space album hardlinks require NTFS (same destination drive); on FAT32 or exFAT destinations, Takeout Studio automatically falls back to standard file copies.
- **Unsigned installer:** Releases are not yet EV code-signed, so Windows Defender SmartScreen prompts on first launch.

---

## Troubleshooting and FAQ

**Does Takeout Studio upload my photos or GPS coordinates to the internet?**
No. Scanning, deduplication, extraction, offline GPS-to-timezone lookup (`tzf-rs`), and EXIF writing all run locally offline. The only optional network call is the GitHub Releases update check, which you can disable in **Settings → App Updates**.

**Can I mix multiple extracted folders, `.zip`, and `.tgz` archives in one run?**
Yes. On **Import & Analyze**, use **Add folder(s)** and **Add .zip / .tgz** to combine any mix of Takeout folders (`Takeout`, `Takeout 2`), `.zip`, and `.tgz` / `.tar.gz` archives. Paths are normalized internally so JSON sidecars match across source boundaries.

**How does Takeout Studio handle UTC vs. local timezones?**
By default (**GPS → Local fallback** in **Review**), Takeout Studio resolves each geotagged item's coordinates offline to its IANA timezone with historical DST, writing local wall-clock time + `OffsetTimeOriginal` to photos, UTC + `Keys:CreationDate` to QuickTime videos, and the true UTC instant to Windows NTFS file times. Photos without GPS fall back to your PC's local timezone (or you can force **System local** or **UTC**).

**How do Album Hardlinks work, and what if my drive is exFAT?**
With **Link albums (0 extra space)** enabled in **Process & Export**, each duplicate photo is exported once to your `YYYY/MM` or flat timeline, metadata is written first, and then NTFS hardlinks are created in `Albums/<Name>/` pointing to the exact same file on disk. If the destination filesystem does not support hardlinks (such as FAT32 or exFAT), it automatically falls back to copying.

**Why did Takeout Studio flag files under "Wrong file extensions"?**
Apps like WhatsApp or older Google Photos exports sometimes save PNG, WebP, or HEIC files with a `.jpg` extension. ExifTool refuses to write metadata when the extension disagrees with the binary file header. Keeping **Auto-fix wrong extensions** enabled renames exported copies to their true extension before writing metadata.

**What happens when a JSON sidecar is missing or has a suspicious date (`1970` / `2099`)?**
In **Review**, you can recover missing dates from filenames (`IMG_`, `PXL_`, `VID_`, `Screenshot_`, WhatsApp) or parent folder years, skip unmatched files, or avoid stamping suspicious `1970`/future timestamps. Photos that already contain valid embedded camera EXIF are also highlighted so you know they are safe.

**Can I stop a large export halfway through?**
Yes. Click **Cancel** on the **Process & Export** screen to stop archive reader threads and workers cleanly and shut down ExifTool. Files already exported remain intact in your destination folder.

---

## Contributing

Contributions, bug reports, and feature suggestions are welcome:

1. **Bug Reports & Feature Requests:** Open an issue on [GitHub](https://github.com/nuweshhh/takeout-studio/issues) with your Windows version, steps to reproduce, and (if relevant) a redacted `takeout-studio-report.json`.
2. **Pull Requests:**
   - Fork the repository and create a focused branch.
   - Follow existing conventions: TypeScript functional components with Tailwind v4 theme variables (`var(--...)`) on the frontend, and idiomatic Rust modules in `src-tauri/src/` on the backend.
   - Verify locally with `cargo test --manifest-path src-tauri/Cargo.toml` and `npm run build` before opening a PR.

---

## License and Acknowledgements

### License

- **Takeout Studio source code:** Licensed under the [MIT License](LICENSE).
- **Bundled ExifTool binary:** Release builds bundle [ExifTool](https://exiftool.org/) by Phil Harvey, dual-licensed under the GNU GPL (v1 or later) and the Artistic License (same terms as Perl). See `src-tauri/resources/THIRD-PARTY-LICENSES.txt` for details.

### Author & Acknowledgements

- Created by **Anshuman Tripathy** ([@nuweshhh](https://github.com/nuweshhh))
- Powered by [Tauri](https://v2.tauri.app/), [ExifTool](https://exiftool.org/) by Phil Harvey, [tzf-rs](https://crates.io/crates/tzf-rs), [chrono-tz](https://crates.io/crates/chrono-tz), [flate2](https://crates.io/crates/flate2), [tar](https://crates.io/crates/tar), [zip](https://crates.io/crates/zip), [infer](https://crates.io/crates/infer), [jwalk](https://crates.io/crates/jwalk), [BLAKE3](https://crates.io/crates/blake3), [Rayon](https://crates.io/crates/rayon), [sysinfo](https://crates.io/crates/sysinfo), [kamadak-exif](https://crates.io/crates/kamadak-exif), [Tailwind CSS](https://tailwindcss.com/), and [Lucide](https://lucide.dev/).