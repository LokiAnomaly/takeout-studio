<div align="center">
  <img src="src-tauri/icons/128x128.png" alt="Takeout Studio icon" width="88" height="88" />
  <h1>Takeout Studio</h1>
  <p><strong>A local-first Windows desktop utility for restoring, auditing, deduplicating, and exporting Google Photos Takeout archives—straight from folders or multi-part <code>.zip</code> files.</strong></p>

  <p>
    <img src="https://img.shields.io/badge/version-0.3.1-111111?style=flat-square" alt="Version 0.3.1" />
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

Takeout Studio indexes extracted Google Photos Takeout folders or multiple `takeout-*.zip` archives directly without manual unzipping, pairs media files with their detached `.json` metadata sidecars across ZIP boundaries, audits file health (wrong extensions, 0-byte/unreadable files, suspicious dates), removes exact byte-level duplicates via `BLAKE3`, and exports a clean, organized library with restored EXIF, QuickTime, GPS, and XMP metadata via a parallel ExifTool worker pool.

![Takeout Studio Overview Dashboard](docs/screenshots/overview.png)
*Overview dashboard summarizing scanned photos, videos, ready-to-process counts, and all 6 audit categories before export.*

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

Most Google Takeout fixers are either terminal scripts that mutate files in place or $39+ closed-source utilities. Takeout Studio is built around **zero-friction archives, visibility, and safety**:

| Takeout Challenge | What Happens by Default | How Takeout Studio Handles It |
| :--- | :--- | :--- |
| **Multi-part `.zip` exports** | Photos in `takeout-001.zip` often have their `.json` sidecar in `takeout-004.zip`, forcing manual extraction and extra disk space. | Indexes multiple `.zip` archives into a virtual logical-path tree (`archive.rs`) for seamless cross-ZIP matching and direct streaming export. |
| **Truncated & modern sidecars** | Google uses `.supplemental-metadata.json` with ~46-char truncation (`.suppl.json`, `.supplemental-met.json`), `(1)` swaps, localized `-edited` suffixes, and unpaired Live Photo `.MOV`/`.MP4` files. | Runs a 5-pass UTF-8-safe fuzzy matcher (`matcher.rs`) covering all truncations, duplicate counter swaps, localized edited copies, and Live Photo siblings. |
| **Broken file extensions** | Messaging apps and Takeout often save PNG, WebP, or HEIC images as `.jpg` (or MP4 as `.mov`), causing ExifTool to reject metadata writes. | Inspects binary magic bytes (`infer`) during scan and export, automatically renaming exported copies to their true extension before ExifTool runs. |
| **Null Island GPS & broken video dates** | Blindly copying `0.0, 0.0` JSON coordinates stamps locationless photos in the ocean; standard EXIF tags don't update video players or Windows Date Created. | Parses JSON natively in Rust (`serde_json`), guards against `0.0, 0.0`, writes QuickTime video atoms + `Keys:GPSCoordinates`, and sets Windows `FileCreateDate`. |
| **Album duplicates & Trash clutter** | Album photos are exported twice (`Photos from YYYY` + album folder), and deleted items remain in `Trash`/`Bin`. | Runs size-filtered parallel `BLAKE3` exact deduplication (`dedup.rs`) and auto-detects localized `Trash`/`Bin` folders. |
| **Risk of data loss** | In-place scripts can corrupt original memories if interrupted or if a bad timestamp (`1970` / `2099`) is written blindly. | Strictly read-only sources, pre-flight disk-space checks, a mandatory Review gate, health audit rules, and graceful mid-export cancellation. |

---

## Features

- **Direct Multi-ZIP Import & Cross-ZIP Matching (`archive.rs`)**
  - Select an extracted folder or multiple `takeout-*.zip` files directly—zero manual unzipping and zero temp-folder extraction.
  - Per-thread `ZipArchive` handle caching (`ZipCache`) via Rayon `map_init` for high-throughput parallel scanning and streaming export without file-handle leaks.
- **Next-Gen Fuzzy Sidecar Matcher (`matcher.rs`)**
  - Handles `.json`, `.supplemental-metadata.json`, and all mid-word truncations (`.suppl.json`, `.supplemental-met.json`, etc.) with UTF-8-safe character slicing.
  - Supports `(N)` duplicate counter swaps, localized `-edited`/`-EFFECTS` inheritance (`-bearbeitet`, `-modifié`, `-editado`, `-edytowano`, etc.), Live Photo `.MP4`/`.MOV` → `.HEIC`/`.JPG` pairing, and localized `Trash`/`Bin` detection.
- **Archive Health Audit & Magic-Byte Repair (`archive.rs`, `dates.rs`)**
  - **Wrong Extension Auto-Fixer:** Detects `PNG`/`WebP`/`HEIC`-as-`.JPG` and `MP4`-as-`.MOV` via `infer` magic bytes and fixes extensions on exported copies.
  - **Corrupted & Suspicious Date Audit:** Flags 0-byte/unreadable files and impossible timestamps (`1970` Unix epoch or future years) in Overview and Review with safe fallback rules.
  - **Existing Camera EXIF Check:** Reads embedded EXIF headers in pure Rust (`kamadak-exif`) during scan so missing-JSON photos that already have valid camera dates are clearly identified.
  - **Wired Date Fallbacks:** Recovers dates from `IMG_`, `PXL_`, `VID_`, `Screenshot_`, and WhatsApp filenames or parent `Photos from YYYY` folders when JSON sidecars are missing.
- **Parallel Metadata Writer & Output Organization (`processor.rs`)**
  - Spawns up to 4 concurrent persistent `exiftool -stay_open True` workers silently (`CREATE_NO_WINDOW`) with UTF-8 charset flags.
  - Native `serde_json` parsing with Null Island (`0.0, 0.0`) GPS guard, QuickTime video tags (`QuickTime:CreateDate`, `TrackCreateDate`, `MediaCreateDate`, `Keys:GPSCoordinates`), Windows `FileCreateDate`/`FileModifyDate`, and optional Favorites (`XMP:Rating=5`) and People tags (`XMP:Subject`).
  - **Output Library Modes:** Preserve Takeout folders, organize chronologically by `YYYY/MM` (+ `Unknown Date/`), or Flat export with collision-safe `_1`, `_2` renaming and smart album handling (*Keep separate*, *Merge into timeline*, or *Skip albums*).
  - **Export Control & Telemetry:** Size-filtered parallel `BLAKE3` deduplication, pre-flight disk-space check (`sysinfo`), live `files/sec` throughput and ETA, and graceful **Cancel** mid-export.
- **Desktop Experience & In-App Updates (`updater.rs`)**
  - 5-stage guided workflow with expandable `(i)` explanations, clickable file-list badges, and downloadable `takeout-studio-report.json` audit logs.
  - Built-in GitHub Releases updater with auto-check toggle, manual check button, and formatted Markdown changelog modal.
  - Frameless custom Windows titlebar and 4 themes (**Monochrome**, **Warm Stone**, **Soft Clay**, **Ash Sage**) with Light/Dark mode.

---

## Workflow at a Glance

Takeout Studio enforces a strict separation between **read-only analysis** and **file execution** across five stages:

```mermaid
flowchart LR
    A[1. Import<br/>Select folder or<br/>multiple .zip archives] --> B[2. Analyze<br/>Cross-ZIP index, fuzzy match,<br/>magic-byte & BLAKE3 audit]
    B --> C[Overview<br/>Inspect totals &<br/>6 audit categories]
    C --> D[3. Review<br/>Inspect file lists &<br/>approve rules]
    D --> E[4. Process & Export<br/>Pre-flight checks, parallel<br/>ExifTool pool & live ETA]
    E --> F[5. Verify & Reports<br/>Inspect summary, error log<br/>& open output folder]
```

| 1. Import | 2. Analyze |
| :---: | :---: |
| ![Import](docs/screenshots/import.png) | ![Analyze](docs/screenshots/analysed.png) |
| *Select an extracted folder or multiple `.zip` archives* | *Cross-ZIP scan, magic-byte audit & BLAKE3 dedup* |

| 3. Review | 4. Process & Export |
| :---: | :---: |
| ![Review](docs/screenshots/review.png) | ![Export](docs/screenshots/export.png) |
| *Inspect flagged files, wrong extensions & audit rules* | *Output layout, parallel EXIF workers, live ETA & Cancel* |

![Reports](docs/screenshots/reports.png)
*5. Verify results, inspect any per-file errors, save `takeout-studio-report.json`, or open the output folder in Explorer.*

---

## Installation

### Supported Operating Systems

- **Windows 10 / Windows 11 (64-bit / x64)** — Primary target platform.
- *macOS and Linux are not currently supported* (the backend uses Windows `explorer` commands and `CREATE_NO_WINDOW` process flags).

### Installing from GitHub Releases

Download the latest Windows installer from [GitHub Releases](https://github.com/nuweshhh/takeout-studio/releases/latest):

- **NSIS Installer (Recommended):** `Takeout Studio_0.3.1_x64-setup.exe`
- **MSI Package:** `Takeout Studio_0.3.1_x64_en-US.msi`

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
2. Click **Select ZIPs** to pick one or more `takeout-*.zip` archives directly (or click **Select folder** for an already-extracted Takeout directory), then click **Analyze archive**.
3. Click **Continue to Overview** to inspect totals across all 6 audit categories.
4. Click **Continue to Review**, inspect any flagged file lists, configure rules (missing dates, duplicates, ambiguous matches, wrong extensions, corrupted/suspicious dates, Trash/Bin, Favorites & People tags), and click **Approve decisions & continue**.
5. On **Process & Export**, choose a separate destination folder, pick your preferred **Folder structure** (`Preserve`, `YYYY/MM`, or `Flat`) and **Album handling**, verify pre-flight checks, and click **Start processing**.
6. Click **Continue to Reports** to review the verification summary, download `takeout-studio-report.json`, or open the restored library in Explorer.

---

## Technology Stack

| Layer | Technology | Role |
| :--- | :--- | :--- |
| **Desktop Framework** | [Tauri v2](https://v2.tauri.app/) | Native Windows shell, IPC bridge, dialog plugin, and NSIS/MSI bundling |
| **Frontend** | React, TypeScript, Vite | Component UI, strict typing, and fast dev/production bundling |
| **Styling & Icons** | Tailwind CSS v4, `lucide-react` | Liquid Glass surface tokens, 4 themes, light/dark modes, and iconography |
| **State Management** | Zustand (`useWorkspaceStore`) | Tracks navigation, scan summaries, review rules, output modes, reports, and updater state |
| **Backend** | Rust (`src-tauri`) | Virtual multi-ZIP indexing, parallel scanning, hashing, and worker pool orchestration |
| **Core Crates** | `zip`, `infer`, `jwalk`, `blake3`, `rayon`, `kamadak-exif`, `chrono`, `regex`, `sysinfo`, `reqwest`, `semver` | Multi-ZIP streaming, magic-byte detection, parallel I/O, cryptographic dedup, EXIF header checks, date parsing, disk checks, and GitHub update checks |
| **Metadata Engine** | [ExifTool](https://exiftool.org/) | Parallel persistent `-stay_open` workers for writing EXIF, QuickTime, GPS, and XMP tags |

---

## Architecture

Takeout Studio cleanly separates presentation (React/TypeScript in the WebView) from filesystem/archive I/O and metadata execution (Rust backend).

```mermaid
flowchart TB
    subgraph Frontend["Frontend (React + TypeScript + Tailwind v4)"]
        UI["Screens & Shell<br/>Overview · Import · Review · Process · Reports · Settings · UpdateModal"]
        Store["Zustand Store<br/>scanSummary · decisions · processReport · updateInfo · theme"]
        UI <--> Store
    end

    subgraph IPC["Tauri v2 IPC Bridge"]
        Cmds["Commands:<br/>scan_takeout · check_preflight · start_export · cancel_export<br/>check_for_update · install_update · open_folder · open_url"]
        Events["Events:<br/>process-progress (current, total, filesPerSec, etaSeconds)"]
    end

    subgraph Backend["Rust Core (src-tauri/src)"]
        Archive["archive.rs<br/>Virtual Folder / Multi-ZIP Layer + infer magic bytes"]
        Scanner["scanner.rs<br/>Parallel audit & cross-ZIP indexing"]
        Matcher["matcher.rs<br/>5-pass UTF-8-safe fuzzy JSON matcher"]
        Dates["dates.rs<br/>kamadak-exif · filename/folder regex · suspicious date check"]
        Dedup["dedup.rs<br/>Size → 64 KB prefix → full BLAKE3 dedup"]
        Processor["processor.rs<br/>sysinfo preflight · streaming copy · 4x ExifTool pool · cancel"]
        Updater["updater.rs<br/>GitHub Releases semver check & installer launch"]
    end

    Exif["Parallel ExifTool Pool (up to 4 workers)<br/>exiftool -stay_open True -charset utf8 -@ -"]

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
    Processor -->|stdin| Exif
    Exif -->|stdout| Processor
    Processor -->|emit| Events
    Events --> UI
```

### Key Architectural Boundaries

- **Frontend responsibilities:** Workflow navigation, theme/mode switching, displaying scan metrics and flagged file lists, capturing user decisions, rendering live throughput/ETA telemetry, and presenting the changelog modal. The frontend never accesses the filesystem directly.
- **Backend responsibilities:** Virtual multi-ZIP and folder indexing, parallel auditing, cross-ZIP sidecar matching, multi-stage BLAKE3 deduplication, streaming extraction/copying, extension auto-fixing, managing up to 4 persistent `exiftool -stay_open` workers with atomic work-stealing and graceful cancellation, and handling GitHub Release update checks.
- **IPC contracts:**
  - `scan_takeout({ path?, paths? })` → Returns `ScanSummary` (counts, sizes, multi-ZIP metadata, and all flagged file lists).
  - `check_preflight({ outputPath })` → Returns `PreflightInfo` (`availableBytes`, `exiftoolAvailable`).
  - `start_export({ sourcePath?, sourcePaths?, outputPath, decisions })` → Streams `process-progress` events (with `filesPerSec` and `etaSeconds`) and returns `ProcessReport`.
  - `cancel_export()` → Signals `AtomicBool` cancellation so active ExifTool workers shut down cleanly.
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
│   │   ├── OverviewScreen.tsx      # Archive summary & 6 audit categories
│   │   ├── ImportAnalyzeScreen.tsx # Folder & multi-ZIP picker + scanner trigger
│   │   ├── ReviewScreen.tsx        # Resolution rules, file inspection & metadata extras
│   │   ├── ProcessExportScreen.tsx # Destination, output modes, pre-flight, live ETA & Cancel
│   │   ├── ReportsScreen.tsx       # Verification summary & JSON report export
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
│   │   ├── archive.rs              # Virtual folder/multi-ZIP reader & infer extension check
│   │   ├── scanner.rs              # Parallel archive scanner & health auditor
│   │   ├── matcher.rs              # 5-pass fuzzy JSON sidecar matcher & Trash detection
│   │   ├── dates.rs                # kamadak-exif, filename/folder regex & suspicious dates
│   │   ├── dedup.rs                # Multi-stage BLAKE3 duplicate detection
│   │   ├── processor.rs            # Parallel streaming export, output modes & ExifTool pool
│   │   ├── updater.rs              # GitHub Releases semver updater
│   │   └── tests.rs                # Unit & synthetic multi-ZIP integration tests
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
git clone https://github.com/nuweshhh/takeout-studio.git
cd takeout-studio
npm install

# 2. Run Rust unit & synthetic multi-ZIP integration tests
cargo test --manifest-path src-tauri/Cargo.toml

# 3. Run in development mode (hot-reloading frontend + Rust backend)
npm run tauri dev

# 4. Build standalone Windows NSIS (.exe) and MSI (.msi) installers
npm run tauri build
```

Every push and pull request to `main` automatically runs `npm run build` and `cargo test` on `windows-latest` via [`.github/workflows/ci.yml`](.github/workflows/ci.yml).

---

## Privacy and Data Safety

- **100% Local Media Processing:** All archive indexing, hashing, extraction, file copying, and ExifTool metadata writing happen locally on your machine. No photos, videos, or metadata ever leave your PC.
- **No Telemetry:** Takeout Studio includes zero analytics or crash-reporting services. The only optional network request is checking the public GitHub Releases API for newer app versions (toggleable in **Settings → App Updates**).
- **Read-Only Sources:** Your original Takeout folders and `.zip` archives are never modified, renamed, or deleted. All writes go exclusively to your chosen output directory.
- **Pre-Flight Disk Space Check:** Compares required archive bytes against available space on the target drive before export starts.
- **Graceful Cancellation & Error Isolation:** Clicking **Cancel** stops active workers cleanly and shuts down ExifTool processes; per-file errors are isolated and logged in `ProcessReport` without crashing the run.
- **Scoped ExifTool Writes:** ExifTool runs with `-overwrite_original` **only on newly exported copies inside your destination folder**, never on source files.

---

## Supported Formats and Limitations

### Supported Inputs & Extensions

| Category | Supported Formats |
| :--- | :--- |
| **Sources** | Extracted Takeout folders or multiple `takeout-*.zip` archives |
| **Images** | `.jpg`, `.jpeg`, `.png`, `.heic`, `.heif`, `.webp`, `.gif`, `.bmp`, `.tif`, `.tiff`, `.dng`, `.raw` |
| **Videos** | `.mp4`, `.mov`, `.m4v`, `.mkv`, `.avi`, `.webm`, `.3gp`, `.mts`, `.wmv` |
| **Metadata** | `.json` (including `.supplemental-metadata.json` and truncated variants) |

### Metadata Fields Written (via ExifTool)

- **Photos:** `DateTimeOriginal`, `CreateDate`, `ModifyDate`, `FileCreateDate`, `FileModifyDate`, `GPSLatitude`/`GPSLatitudeRef`, `GPSLongitude`/`GPSLongitudeRef` (with `0.0, 0.0` Null Island guard), `ImageDescription`, `XMP:Description`, optional `XMP:Rating=5` (Favorites), and `XMP:Subject` (People tags).
- **Videos (`.mp4`, `.mov`, `.m4v`, `.3gp`):** `QuickTime:CreateDate`, `QuickTime:ModifyDate`, `TrackCreateDate`, `MediaCreateDate`, `FileCreateDate`, `FileModifyDate`, and `Keys:GPSCoordinates`.

### Known Limitations

- **Windows x64 only:** macOS and Linux builds are not currently supported.
- **Container format constraints:** ExifTool's ability to embed specific EXIF/GPS tags varies by container format (for example, `.gif` or `.webm` do not support all standard EXIF tags).
- **`.tgz` archives:** Direct archive streaming currently supports `.zip` archives; `.tgz` Takeout exports should be extracted first.

---

## Troubleshooting and FAQ

**Does Takeout Studio upload my photos or connect to the internet?**
No. All scanning, deduplication, extraction, and EXIF writing run 100% offline. The only optional network call is the GitHub Releases update check, which you can disable in **Settings → App Updates**.

**Can I process multiple Takeout `.zip` archives without unzipping them?**
Yes. On **Import & Analyze**, click **Select ZIPs** and pick all of your `takeout-*.zip` parts at once. Takeout Studio matches photos in one ZIP to JSON sidecars in another and streams them straight to your destination folder.

**Why did Takeout Studio flag files under "Wrong file extensions"?**
Apps like WhatsApp or older Google Photos exports sometimes save PNG, WebP, or HEIC files with a `.jpg` extension. ExifTool refuses to write metadata when the extension disagrees with the file header. Keeping **Auto-fix mismatched extensions** enabled renames exported copies to their true extension before writing metadata.

**What happens when a JSON sidecar is missing or has a suspicious date (`1970` / `2099`)?**
In **Review**, you can recover missing dates from filenames (`IMG_`, `PXL_`, `VID_`, `Screenshot_`, WhatsApp) or parent folder years, skip unmatched files, or avoid stamping suspicious `1970`/future timestamps. Photos that already contain valid embedded camera EXIF are also highlighted so you know they are safe.

**Can I stop a large export halfway through?**
Yes. Click **Cancel** on the **Process & Export** screen to stop all worker threads and shut down ExifTool cleanly. Files already exported remain intact in your destination folder.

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
- Powered by [Tauri](https://v2.tauri.app/), [ExifTool](https://exiftool.org/) by Phil Harvey, [zip](https://crates.io/crates/zip), [infer](https://crates.io/crates/infer), [jwalk](https://crates.io/crates/jwalk), [BLAKE3](https://crates.io/crates/blake3), [Rayon](https://crates.io/crates/rayon), [sysinfo](https://crates.io/crates/sysinfo), [kamadak-exif](https://crates.io/crates/kamadak-exif), [Tailwind CSS](https://tailwindcss.com/), and [Lucide](https://lucide.dev/).