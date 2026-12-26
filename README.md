<div align="center">
  <img src="src-tauri/icons/128x128.png" alt="Takeout Studio icon" width="88" height="88" />
  <h1>Takeout Studio</h1>
  <p><strong>A local-first Windows desktop utility for restoring, deduplicating, and exporting Google Photos Takeout archives.</strong></p>

  <p>
    <img src="https://img.shields.io/badge/version-0.1.0-111111?style=flat-square" alt="Version 0.1.0" />
    <img src="https://img.shields.io/badge/platform-Windows%20x64-111111?style=flat-square" alt="Windows x64" />
    <img src="https://img.shields.io/badge/built%20with-Tauri%20v2%20%2B%20Rust-111111?style=flat-square" alt="Tauri v2 + Rust" />
    <img src="https://img.shields.io/badge/processing-100%25%20Offline-111111?style=flat-square" alt="100% Offline" />
  </p>
</div>

---

Takeout Studio scans extracted Google Photos Takeout folders, pairs media files with their detached `.json` metadata sidecars, detects exact byte-level duplicates, lets you review flagged items before touching any files, and exports a restored copy of your library to a separate destination folder with original capture dates, GPS coordinates, and descriptions written back into file metadata via ExifTool.

> **Development Status:** Early release (`v0.1.0`). The end-to-end Windows desktop workflow (Import → Analyze → Review → Process → Verify & Export) is implemented and buildable as standalone NSIS (`.exe`) and MSI (`.msi`) installers. Some review rule behaviors remain partially implemented (see [Features](#features) and [Supported Formats and Limitations](#supported-formats-and-limitations)).

![Takeout Studio Overview Dashboard](docs/screenshots/overview.png)
*Overview dashboard summarizing scanned photos, videos, ready-to-process counts, and items requiring review before export.*

---

## Table of Contents

- [Why Takeout Studio?](#why-takeout-studio)
- [Features](#features)
- [How It Works](#how-it-works)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Technology Stack](#technology-stack)
- [Architecture](#architecture)
- [Project Structure](#project-structure)
- [Development Setup](#development-setup)
- [Privacy and Data Safety](#privacy-and-data-safety)
- [Supported Formats and Limitations](#supported-formats-and-limitations)
- [Troubleshooting and FAQ](#troubleshooting-and-faq)
- [Contributing](#contributing)
- [License and Acknowledgements](#license-and-acknowledgements)

---

## Why Takeout Studio?

Google Takeout exports your Google Photos library in a format that is difficult to import cleanly into local photo managers, NAS drives, or other cloud services:

| Takeout Challenge | What Happens by Default | How Takeout Studio Handles It |
| :--- | :--- | :--- |
| **Detached JSON sidecars** | Capture timestamps, GPS coordinates, and descriptions are stored in separate `.json` files instead of inside the image or video. | Runs a multi-pass fuzzy matcher (`matcher.rs`) and writes metadata back into exported copies using a persistent `exiftool -stay_open` worker. |
| **Truncated & mangled filenames** | Google truncates long filenames at ~46 characters, swaps duplicate suffixes like `(1)`, and appends `-edited` to modified copies, breaking naive filename matching. | Applies multi-pass matching for exact names, truncated prefixes, duplicate counter swaps, and `-edited` variants. |
| **Album duplicates** | Any photo inside an album is exported twice—once in `Photos from YYYY` and again inside the album folder. | Detects exact byte-identical files using parallel `BLAKE3` hashing (size grouping + 64 KB prefix hashing during analysis, full-file hashing during export). |
| **Uncertain or missing metadata** | Long shared prefixes or missing sidecars can cause silent date corruption if a tool guesses blindly. | Separates analysis from execution, flags missing and ambiguous items in a Review queue, and lets you inspect exact file lists before exporting. |
| **Risk of data loss** | Scripts that modify archives in place can corrupt or overwrite original memories if interrupted. | Treats the source folder as strictly read-only, validates destination disk space beforehand, and writes only to a separate output directory. |

---

## Features

### Implemented

- **Archive Scanning & Analysis**
  - Native Windows folder picker via Tauri dialog plugin.
  - Parallel directory traversal (`jwalk`) counting photos, videos, JSON sidecars, detected albums, archive size, and ignored non-media files.
  - Multi-pass fuzzy JSON sidecar matcher (`matcher.rs`) handling exact matches, 46-character truncated filenames, `(1)` counter swaps, and `-edited` variants.
  - Parallel `BLAKE3` exact duplicate detection (`dedup.rs`).
- **Interactive Review Queue**
  - Plain-English categories for missing photo details, duplicate photos & videos, and uncertain matches.
  - Expandable `(i)` info panels explaining why each issue occurs in Google Takeout exports.
  - Clickable item-count badges revealing the exact list of flagged file paths.
  - Explicit approval gate required before Stage 4 (Process & Export) unlocks.
- **Safe Export & Metadata Restoration**
  - Pre-flight destination disk-space check (`sysinfo`) comparing required archive bytes against available drive space.
  - Pre-flight ExifTool availability check (bundled `resources/exiftool.exe`, adjacent `exiftool.exe`, or system `PATH`).
  - Persistent `exiftool -stay_open True` worker spawned silently without console window flashes (`CREATE_NO_WINDOW`).
  - Embeds `DateTimeOriginal`, `FileModifyDate`, `GPSLatitude`/`GPSLatitudeRef`, `GPSLongitude`/`GPSLongitudeRef`, and `ImageDescription` from matched JSON sidecars.
  - Duplicate skipping when **Keep one copy** (`keep_first`) is selected, and unmatched file skipping when **Skip unmatched files** (`skip`) is selected.
  - Real-time export progress bar and current-file streaming via Tauri events.
- **Verification Reports & Desktop Experience**
  - Post-export summary showing exported files, metadata writes, skipped files, and per-file error logs.
  - One-click **Save JSON log** download and **Open in Explorer** button.
  - Frameless custom Windows titlebar with custom app icon and native window controls.
  - 4 curated themes (**Monochrome**, **Warm Stone**, **Soft Clay**, **Ash Sage**) with Light/Dark mode toggling.

### Partially Implemented

- **Missing-Date Fallback Rules:** The Review UI offers **Parse date from filename** (`parse_filename`) and **Keep original file dates** (`use_folder_year`). Currently, both options copy unmatched files as-is without modifying timestamps; regex filename date parsing is not yet executed in `processor.rs`.
- **Ambiguous Match Resolution:** The Review UI offers **Keep original file as-is** (`skip`) and **Use closest match** (`use_first_match`). Currently, ambiguous matches are copied as-is without writing metadata to avoid attaching the wrong sidecar.

### Planned

- Direct `.zip` / `.tgz` Takeout archive extraction without manual unzipping.
- Filename-based timestamp recovery (e.g., `IMG_YYYYMMDD_HHMMSS`, WhatsApp naming patterns) for media missing JSON sidecars.
- Closest-match selection logic for `use_first_match` on ambiguous sidecars.
- Custom output folder reorganization rules (e.g., flattening into `YYYY/MM` structures).
- Automated Rust unit/integration test suite and CI release builds.

---

## How It Works

Takeout Studio enforces a strict separation between **read-only analysis** and **file execution** across five workflow stages:

```mermaid
flowchart LR
    A[1. Import<br/>Select extracted folder] --> B[2. Analyze<br/>Parallel scan, fuzzy JSON match,<br/>BLAKE3 duplicate detection]
    B --> C[Overview<br/>Inspect totals &<br/>flagged categories]
    C --> D[3. Review<br/>Inspect file lists &<br/>approve resolution rules]
    D --> E[4. Process & Export<br/>Disk-space & ExifTool pre-flight,<br/>copy & embed EXIF metadata]
    E --> F[5. Verify & Export<br/>Review report, error log,<br/>open output folder]
```

### 1. Import

Select an extracted Google Photos Takeout directory (either the root `Takeout` folder or the `Google Photos` subfolder). No files are modified during selection or scanning.

![Import screen](docs/screenshots/import.png)
*Import & Analyze screen with native folder selection and read-only source guarantee.*

### 2. Analyze

The Rust backend traverses the folder in parallel, indexes `.json` sidecars per directory, runs fuzzy matching against media files, and identifies exact byte-identical duplicates via `BLAKE3`.

![Analysis results](docs/screenshots/analysed.png)
*Completed analysis displaying media counts, archive size, JSON sidecars, detected albums, and ignored files.*

### 3. Review

Before export is unlocked, you review flagged categories—missing metadata, duplicates, and uncertain matches—inspect individual file lists, and approve your resolution rules.

![Review and resolution rules](docs/screenshots/review.png)
*Review screen with expandable explanations, file-list inspection badges, and bulk resolution rules.*

### 4. Process & Export

Choose a separate destination folder. Takeout Studio checks available free space on the target drive and verifies whether ExifTool is available, then copies eligible files while preserving relative folder structure and writing matched metadata via a persistent `exiftool` process.

![Process and export screen](docs/screenshots/export.png)
*Process & Export screen showing destination selection, disk-space validation, and ExifTool engine status.*

### 5. Verify & Reports

Once processing completes, the Reports screen displays totals for exported files, embedded metadata writes, skipped items, and any per-file errors. You can open the output directory in Windows File Explorer or save a timestamped `takeout-studio-report.json` audit log.

![Verification and export report](docs/screenshots/reports.png)
*Reports screen displaying verification counts, output path actions, and error log status.*

---

## Installation

### Supported Operating Systems

- **Windows 10 / Windows 11 (64-bit / x64)** — Primary target platform.
- *macOS and Linux are not currently supported or tested* (the backend uses Windows-specific `explorer` commands and `CREATE_NO_WINDOW` process flags).

### Installing from a Built Package

Pre-built GitHub Releases are not yet published. Once built locally (see [Development Setup](#development-setup)), two Windows installers are generated in `src-tauri/target/release/bundle/`:

- **NSIS Installer (Recommended):** `src-tauri/target/release/bundle/nsis/Takeout Studio_0.1.0_x64-setup.exe`
- **MSI Installer:** `src-tauri/target/release/bundle/msi/Takeout Studio_0.1.0_x64_en-US.msi`

Run the `.exe` or `.msi` installer and follow the on-screen prompts.

### ExifTool Dependency

Takeout Studio uses [ExifTool](https://exiftool.org/) to write dates, GPS coordinates, and descriptions into exported media files. It resolves ExifTool in this order:

1. `<install-dir>/resources/exiftool.exe` (bundled when built with ExifTool in `src-tauri/resources/`)
2. `<install-dir>/exiftool.exe`
3. `exiftool` on your system `PATH`

If ExifTool is not found, Takeout Studio displays an amber warning on the Process & Export screen. You can still copy and deduplicate files, but EXIF metadata will not be embedded.

### Uninstallation

Uninstall **Takeout Studio** via **Windows Settings → Apps → Installed apps** (or **Control Panel → Programs and Features**). Uninstalling does not delete any of your source Takeout folders or exported photo libraries.

---

## Getting Started

1. **Extract your Google Takeout ZIPs** into a single folder on your PC (for example, `D:\Takeout`).
2. **Launch Takeout Studio** and click **Import & Analyze** in the left sidebar.
3. Click **Browse**, select your extracted `Takeout` or `Google Photos` folder, and click **Analyze archive**.
4. Click **Continue to Overview** in the bottom-right footer to review total photos, videos, and flagged items.
5. Click **Continue to Review**, choose your preferred rules for missing details, duplicates, and uncertain matches, and click **Approve decisions & continue**.
6. On **Process & Export**, click **Choose folder** to select a **separate** destination folder with enough free space, verify that pre-flight checks pass, and click **Start processing**.
7. When processing completes, click **Continue to Reports** to inspect the verification summary, save `takeout-studio-report.json`, or click **Open in Explorer** to view your restored library.

---

## Technology Stack

| Layer | Technology | Role |
| :--- | :--- | :--- |
| **Desktop Framework** | [Tauri v2](https://v2.tauri.app/) | Native Windows shell, IPC bridge, dialog plugin, and NSIS/MSI bundling |
| **Frontend** | React, TypeScript, Vite | Component UI, strict typing, and fast dev/production bundling |
| **Styling & Icons** | Tailwind CSS v4, `lucide-react` | Custom Liquid Glass surface tokens, 4 themes, light/dark modes, and iconography |
| **State Management** | Workspace Store (`useWorkspaceStore`) | Tracks active navigation, scan results, review decisions, output path, and export reports |
| **Backend** | Rust (`src-tauri`) | High-throughput filesystem scanning, fuzzy matching, hashing, and process management |
| **Data Processing** | `jwalk`, `blake3`, `rayon`, `sysinfo` | Parallel directory walking, cryptographic deduplication, multi-threaded execution, and disk-space checks |
| **Metadata Engine** | [ExifTool](https://exiftool.org/) | Persistent `-stay_open` worker for writing EXIF/XMP timestamps, GPS data, and descriptions |

---

## Architecture

Takeout Studio cleanly separates presentation (React/TypeScript in the WebView) from filesystem I/O and metadata execution (Rust backend).

```mermaid
flowchart TB
    subgraph Frontend["Frontend (React + TypeScript + Tailwind v4)"]
        UI["Screens & Shell<br/>Import · Overview · Review · Process · Reports · Settings"]
        Store["Workspace Store<br/>scanSummary · decisions · processReport · theme"]
        UI <--> Store
    end

    subgraph IPC["Tauri v2 IPC Bridge"]
        Cmds["Commands:<br/>scan_takeout · check_preflight · start_export · open_folder · open_url"]
        Events["Events:<br/>process-progress"]
    end

    subgraph Backend["Rust Core (src-tauri/src)"]
        Scanner["scanner.rs<br/>jwalk traversal"]
        Matcher["matcher.rs<br/>Multi-pass fuzzy JSON matcher"]
        Dedup["dedup.rs<br/>BLAKE3 size + prefix hashing"]
        Processor["processor.rs<br/>sysinfo preflight · fs::copy · ExifTool worker"]
    end

    Exif["ExifTool Process<br/>exiftool -stay_open True -@ -"]

    UI -->|invoke| Cmds
    Cmds --> Scanner
    Cmds --> Processor
    Scanner --> Matcher
    Scanner --> Dedup
    Processor --> Matcher
    Processor <-->|stdin / stdout| Exif
    Processor -->|emit| Events
    Events --> UI
```

### Key Architectural Boundaries

- **Frontend responsibilities:** Workflow navigation, theme/mode switching, displaying scan metrics and flagged file lists, capturing user decisions, and rendering live progress and reports. The frontend never accesses the filesystem directly.
- **Backend responsibilities:** Parallel scanning, JSON sidecar indexing and matching, BLAKE3 hashing, disk-space pre-flight checks, file copying, and managing the `exiftool -stay_open` child process lifecycle.
- **IPC communication:**
  - `scan_takeout(path)` → Returns `ScanSummary` (counts, sizes, and flagged file lists).
  - `check_preflight(outputPath)` → Returns `PreflightInfo` (`availableBytes`, `exiftoolAvailable`).
  - `start_export(sourcePath, outputPath, decisions)` → Streams `process-progress` events every 10 files (and on completion) and returns `ProcessReport`.
  - `open_folder(path)` / `open_url(url)` → Launches Windows Explorer for local output folders or `https://` links.

---

## Project Structure

```text
takeout-studio/
├── docs/
│   └── screenshots/              # README application screenshots
│       ├── overview.png
│       ├── import.png
│       ├── analysed.png
│       ├── review.png
│       ├── export.png
│       └── reports.png
├── public/
│   └── icon.png                  # Titlebar icon asset
├── src/
│   ├── components/
│   │   └── shell/
│   │       └── Titlebar.tsx      # Frameless custom window titlebar
│   ├── screens/
│   │   ├── OverviewScreen.tsx    # Archive summary dashboard
│   │   ├── ImportAnalyzeScreen.tsx # Folder picker and scanner trigger
│   │   ├── ReviewScreen.tsx      # Bulk resolution rules and file inspection
│   │   ├── ProcessExportScreen.tsx # Destination picker, pre-flight, live progress
│   │   ├── ReportsScreen.tsx     # Verification summary and JSON report export
│   │   └── SettingsScreen.tsx    # Themes, privacy guarantees, engine stack, about
│   ├── store/
│   │   └── useWorkspaceStore.ts  # Shared application state
│   └── App.tsx                   # Shell layout, sidebar, stepper, screen routing
├── src-tauri/
│   ├── icons/                    # Generated Windows .ico and .png app icons
│   ├── resources/                # Bundled exiftool.exe and exiftool_files/ (optional)
│   ├── src/
│   │   ├── lib.rs                # Tauri command registration and app entry
│   │   ├── models.rs             # Shared Serde structs for IPC payloads
│   │   ├── scanner.rs            # Parallel archive scanner
│   │   ├── matcher.rs            # Multi-pass fuzzy JSON sidecar matcher
│   │   ├── dedup.rs              # BLAKE3 duplicate detection
│   │   └── processor.rs          # Pre-flight checks, copy pipeline, ExifTool worker
│   ├── Cargo.toml                # Rust dependencies
│   └── tauri.conf.json           # Tauri window, bundle, icon, and resource config
├── package.json                  # Frontend scripts and dependencies
└── README.md
```

---

## Development Setup

### Prerequisites

- **Node.js** (LTS) and **npm**
- **Rust toolchain** (`rustup`, `cargo`)
- **Microsoft C++ Build Tools** and **WebView2** (required by Tauri v2 on Windows)
- **ExifTool** (optional for dev, required to test EXIF metadata writes): download the Windows 64-bit zip from [exiftool.org](https://exiftool.org/), rename `exiftool(-k).exe` to `exiftool.exe`, and either add it (with `exiftool_files/`) to your system `PATH` or place both inside `src-tauri/resources/` for release builds.

### Commands

```powershell
# 1. Clone the repository
git clone [https://github.com/nuweshhh/takeout-studio.git](https://github.com/nuweshhh/takeout-studio.git)
cd takeout-studio

# 2. Install frontend dependencies
npm install

# 3. Run in development mode (hot-reloading frontend + Rust backend)
npm run tauri dev

# 4. Build standalone Windows NSIS (.exe) and MSI (.msi) installers
npm run tauri build
```

#### Regenerating Application Icons

If you replace the source icon (`app-icon.png`), regenerate all required sizes with:

```powershell
npm run tauri icon app-icon.png
```

> **Testing & Linting:** Automated unit/integration test suites and dedicated linter scripts are not yet configured in this repository.

---

## Privacy and Data Safety

- **100% Local Processing:** All scanning, hashing, file copying, and ExifTool metadata writing happen locally on your machine. No photos, videos, or metadata are uploaded to any server.
- **No Telemetry:** Takeout Studio does not include analytics, crash-reporting services, or background network calls. The only outbound action is opening explicit `https://` links (GitHub profile/repository) in your default browser when you click them in **Settings → About**.
- **Read-Only Source:** Your original Google Takeout folder is never written to, renamed, or deleted. All operations read from the source folder and write exclusively to the destination folder you select.
- **Pre-Flight Disk Space Check:** Before starting an export, Takeout Studio compares the total source archive size against available free space on the destination drive and blocks export if space is insufficient.
- **Per-File Error Isolation:** If copying a file or creating a subfolder fails, the error is recorded in the final `ProcessReport` and processing continues for remaining files rather than crashing silently.
- **ExifTool Overwrite Scope:** ExifTool runs with `-overwrite_original` **only on the newly copied files inside your destination folder**, never on the source archive.

---

## Supported Formats and Limitations

### Verified Supported Extensions

| Category | Supported Extensions |
| :--- | :--- |
| **Images** | `.jpg`, `.jpeg`, `.png`, `.heic`, `.heif`, `.webp`, `.gif`, `.bmp`, `.tif`, `.tiff`, `.dng`, `.raw` |
| **Videos** | `.mp4`, `.mov`, `.m4v`, `.mkv`, `.avi`, `.webm`, `.3gp`, `.mts`, `.wmv` |
| **Metadata** | `.json` (Google Photos Takeout sidecars) |

### Metadata Fields Written (via ExifTool)

When a `.json` sidecar is matched and ExifTool is available, Takeout Studio maps:

- `PhotoTakenTimeTimestamp` → `DateTimeOriginal` and `FileModifyDate`
- `GeoDataLatitude` → `GPSLatitude` and `GPSLatitudeRef`
- `GeoDataLongitude` → `GPSLongitude` and `GPSLongitudeRef`
- `Description` → `ImageDescription`

### Known Limitations

- **Extracted folders only:** `.zip` and `.tgz` archives must be extracted before importing.
- **Windows only:** `open_folder`, `open_url`, and ExifTool console suppression currently target Windows.
- **Unmatched & ambiguous files:** As noted in [Features](#features), `parse_filename`, `use_folder_year`, and `use_first_match` currently copy files as-is rather than rewriting timestamps from filenames or applying a guessed sidecar.
- **ExifTool format constraints:** ExifTool's ability to embed specific EXIF/GPS tags varies by container format (for example, some `.png`, `.gif`, or `.webm` files do not support all standard EXIF tags).
- **Large archive hash pass during export:** When **Keep one copy** is enabled, `processor.rs` computes full-file `BLAKE3` hashes sequentially during export, which scales with total archive size and disk read speed.

---

## Troubleshooting and FAQ

**Does Takeout Studio upload my photos or connect to the internet?**
No. All scanning, deduplication, copying, and EXIF writing run offline on your local computer.

**Are my original Takeout files modified?**
No. Takeout Studio reads your source folder without modifying it and writes restored files to the separate output folder you choose.

**Why does Process & Export show an amber warning for ExifTool?**
Takeout Studio could not find `exiftool.exe` in `<app>/resources/`, `<app>/`, or your Windows `PATH`. You can still export and deduplicate files, or add `exiftool.exe` (alongside its `exiftool_files/` folder) to `PATH` or `src-tauri/resources/` and restart the app to enable EXIF writing.

**Can I process multiple Takeout ZIP archives at once?**
Extract all of your Takeout ZIPs into one merged parent folder (e.g., `D:\Takeout`) and select that folder in **Import & Analyze**. Direct ZIP import is not yet implemented.

**What happens when a JSON sidecar is missing?**
If you select **Skip unmatched files** in Review, those files are omitted from export and counted under **Skipped**. Otherwise, they are copied to the output folder with their existing file metadata untouched.

**What happens when metadata is ambiguous (multiple possible JSON matches)?**
To prevent applying the wrong date or location, Takeout Studio flags these items in Review and copies them as-is without overwriting their metadata.

**Where are processed files saved?**
Inside the exact destination folder you chose on the **Process & Export** screen, preserving the relative folder structure of your Takeout archive. You can open it directly from the **Reports** screen via **Open in Explorer**.

**What happens if a file fails to copy?**
The error is logged with the filename and reason in the **Reports** screen (and included if you download `takeout-studio-report.json`), while the rest of the export continues.

---

## Contributing

Contributions, bug reports, and feature suggestions are welcome:

1. **Bug Reports & Feature Requests:** Open an issue on [GitHub](https://github.com/nuweshhh/takeout-studio/issues) with your Windows version, steps to reproduce, and (if relevant) the exported `takeout-studio-report.json` with personal filenames redacted.
2. **Pull Requests:**
   - Fork the repository and create a focused branch for your change.
   - Follow existing conventions: TypeScript functional components with Tailwind v4 theme variables (`var(--...)`) on the frontend, and idiomatic Rust modules in `src-tauri/src/` on the backend.
   - Verify your changes locally with `npm run tauri dev` and ensure `npm run tauri build` succeeds cleanly before opening a PR.

---

## License and Acknowledgements

### License

- **Takeout Studio source code:** Licensed under the [MIT License](LICENSE).
- **Bundled ExifTool binary:** Release builds bundle [ExifTool](https://exiftool.org/) by Phil Harvey, which is dual-licensed under the GNU GPL (v1 or later) and the Artistic License (same terms as Perl). See `src-tauri/resources/THIRD-PARTY-LICENSES.txt` for details.

### Author & Acknowledgements

- Created by **Anshuman Tripathy** ([@nuweshhh](https://github.com/nuweshhh))
- Powered by [Tauri](https://v2.tauri.app/), [ExifTool](https://exiftool.org/) by Phil Harvey, [jwalk](https://crates.io/crates/jwalk), [BLAKE3](https://crates.io/crates/blake3), [Rayon](https://crates.io/crates/rayon), [sysinfo](https://crates.io/crates/sysinfo), [Tailwind CSS](https://tailwindcss.com/), and [Lucide](https://lucide.dev/).