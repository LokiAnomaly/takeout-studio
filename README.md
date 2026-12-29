<div align="center">
  <img src="src-tauri/icons/128x128.png" alt="Takeout Studio icon" width="88" height="88" />
  <h1>Takeout Studio</h1>
  <p><strong>A local-first desktop utility for Windows, macOS, and Linux that restores, audits, deduplicates, and exports Google Photos Takeout archives—straight from multiple folders, <code>.zip</code>, or <code>.tgz</code> / <code>.tar.gz</code> archives.</strong></p>

  <p>
    <img src="https://img.shields.io/badge/version-0.7.1-111111?style=flat-square" alt="Version 0.7.1" />
    <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-111111?style=flat-square" alt="Windows | macOS | Linux" />
    <img src="https://img.shields.io/badge/built%20with-Tauri%20v2%20%2B%20Rust-111111?style=flat-square" alt="Tauri v2 + Rust" />
    <img src="https://img.shields.io/badge/processing-100%25%20Offline-111111?style=flat-square" alt="100% Offline" />
    <img src="https://img.shields.io/badge/License-MIT-111111?style=flat-square" alt="MIT License" />
    <a href="https://github.com/nuweshhh/takeout-studio/actions/workflows/ci.yml">
      <img src="https://img.shields.io/github/actions/workflow/status/nuweshhh/takeout-studio/ci.yml?branch=main&style=flat-square&label=CI" alt="CI" />
    </a>
  </p>

  <p>
    <a href="https://github.com/nuweshhh/takeout-studio/releases/latest"><strong>Download Latest Release (Windows · macOS · Linux)</strong></a>
  </p>
</div>

> **Native Windows version:** there is also a [Slint port of Takeout Studio](native/README.md), with screenshots and build instructions.

> **Local-first & read-only by design:** Your original Takeout folders, `.zip`, and `.tgz` archives are never modified, renamed, or deleted. Scanning, deduplication, offline GPS timezone lookup, and EXIF restoration run 100% locally on your machine—zero photo, video, coordinate, or metadata uploads ever happen.

---

Takeout Studio indexes one or more extracted Google Photos Takeout folders, `takeout-*.zip` parts, or `.tgz` / `.tar.gz` archives directly without manual extraction, pairs media files with their detached `.json` sidecars across source boundaries, converts UTC timestamps to local capture times offline using GPS-to-IANA timezone lookup, audits file health (wrong extensions, 0-byte/unreadable files, suspicious dates), removes exact byte-level duplicates via `BLAKE3`, and exports a clean library—with optional zero-bloat album hardlinks and power-cut resilient checkpoints—through a disk-aware parallel ExifTool pool.

![Takeout Studio Sources & Analysis](docs/screenshots/overview.png)
*Sources view combining multi-source import, drag-and-drop, scan progress, and inline summary metrics before review.*

---

## Table of Contents

- [Why Takeout Studio?](#why-takeout-studio)
- [Privacy, Security & Data Safety](#privacy-security--data-safety)
- [Features](#features)
- [Workflow at a Glance](#workflow-at-a-glance)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Technology Stack](#technology-stack)
- [Architecture](#architecture)
- [Project Structure](#project-structure)
- [Development Setup & Testing](#development-setup--testing)
- [Supported Formats and Limitations](#supported-formats-and-limitations)
- [Troubleshooting and FAQ](#troubleshooting-and-faq)
- [Contributing](#contributing)
- [License and Acknowledgements](#license-and-acknowledgements)

---

## Why Takeout Studio?

Most Google Takeout fixers are either terminal scripts that mutate files in place or paid closed-source utilities. Takeout Studio is built around **zero-friction archives, accuracy, speed, and data safety**:

| Takeout Challenge | What Happens by Default | How Takeout Studio Handles It |
| :--- | :--- | :--- |
| **Multi-folder, `.zip` & `.tgz` exports** | Photos in one part or folder (`Takeout 1`, `takeout-001.zip`, `takeout-001.tgz`) often have their `.json` sidecar in another, forcing manual merging and extra disk space. | Normalizes logical paths across multiple folders, `.zip`, and `.tgz` / `.tar.gz` archives (`archive.rs`) for cross-source sidecar matching and direct single-pass streaming export. |
| **UTC vs. local timezone shift** | Google Takeout stores UTC Unix timestamps, while EXIF viewers treat `DateTimeOriginal` as local camera time—shifting capture times by hours. | Runs an embedded offline GPS-to-IANA lookup (`tzf-rs` + `chrono-tz`) with historical DST, writing local time + EXIF 2.31 `OffsetTimeOriginal` for photos and `Keys:CreationDate` for QuickTime videos. |
| **Interrupted 200 GB–500 GB runs** | A power cut, OS update, or accidental cancel at 70% forces you to restart multi-hour exports from scratch. | Writes a synced `.takeout-studio-checkpoint.jsonl` log (`checkpoint.rs`) with propagated I/O error reporting, safe relative-path validation, and output byte-size checks, offering **Resume export** or **Start fresh** automatically. |
| **Camera EXIF vs. fallback dates** | Filename or folder-year fallbacks on files without Google JSON sidecars can overwrite valid embedded camera dates. | Preserves existing valid embedded camera EXIF dates when applying `parse_filename` or `use_folder_year` fallbacks (`processor/metadata.rs`, `processor/mod.rs`). |
| **Truncated, modern & BOM sidecars** | Google uses `.supplemental-metadata.json` with ~46-char truncation (`.suppl.json`, `.supplemental-met.json`), `(1)` swaps, localized `-edited` suffixes, unpaired Live Photos, and Windows-edited files may include a UTF-8 BOM. | Runs a 5-pass UTF-8-safe fuzzy matcher (`matcher.rs`) with BOM stripping covering truncations, duplicate counter swaps, localized edited copies, and Live Photo siblings. |
| **Broken file extensions & OS junk** | Messaging apps save PNG/WebP/HEIC files as `.jpg` (causing ExifTool to reject writes), while macOS drives/ZIPs leave `.DS_Store`, `._*`, and `__MACOSX/` artifacts. | Inspects binary magic bytes (`infer`) to auto-fix extensions on exported copies and filters `.DS_Store`, `._*`, and `__MACOSX/` across all platforms. |
| **Null Island GPS & broken video/OS dates** | Blindly copying `0.0, 0.0` JSON coordinates stamps locationless photos in the ocean; standard EXIF tags do not update QuickTime players or Windows/macOS creation dates. | Parses JSON natively in Rust (`serde_json`), guards against `0.0, 0.0`, writes UTC QuickTime video atoms + local `Keys:CreationDate` + `Keys:GPSCoordinates`, and stamps Windows & macOS APFS `birthtime` natively in Rust. |
| **Album duplicates & disk bloat** | Album photos are exported twice (`Photos from YYYY` + album folder), doubling disk usage if kept alongside a timeline, and deleted items remain in `Trash`/`Bin`. | Runs 3-stage parallel `BLAKE3` deduplication (`dedup.rs`), supports **zero-space album hardlinks** (NTFS/APFS/ext4 with automatic copy fallback on FAT32/exFAT), and filters localized `Trash`/`Bin` folders. |
| **Slow exports & data-loss risk** | Copy-then-rewrite pipelines double disk writes, while in-place scripts risk corrupting originals, overlapping destinations, or stamping `1970`/`2099` dates. | Enforces strictly read-only sources, blocks overlapping source/destination folders, rejects concurrent export sessions in the backend, runs single-pass `exiftool -o` + Smart EXIF Skip, checks free disk space pre-flight, and respawns crashed ExifTool workers automatically. |

---

## Privacy, Security & Data Safety

Your photo library is irreplaceable. Every stage of Takeout Studio is built around keeping source files untouched, narrowing the app's attack surface, and recovering cleanly from interruptions or malformed archives.

| Layer | Protection | How It Works in Code |
| :--- | :--- | :--- |
| **Source Protection** | Strictly read-only inputs | Sources are indexed and read in place; exports write strictly to a separate destination. Folder exports use `exiftool -o <dest>`, and `-overwrite_original` runs only on newly copied or extracted destination files (`processor/exiftool.rs`). |
| **Overlap Prevention** | Blocks recursive/self-overwriting exports | Rust canonicalizes source and destination paths—resolving symlinks, Windows `\\?\` prefixes, and not-yet-created folders—and rejects exporting into a source folder, inside a source folder, or into a parent directory containing one (`processor/paths.rs`). |
| **Single-Session Ownership** | Backend-enforced export lock | `ExportCancelState::begin_session()` rejects concurrent `start_export` calls so a second invocation cannot replace the active cancellation token or race on checkpoints (`processor/cancel.rs`, `lib.rs`). |
| **Offline Processing** | Zero cloud uploads, zero telemetry | Archive parsing, `BLAKE3` hashing, offline GPS-to-IANA timezone conversion (`tzf-rs` + `chrono-tz`), and ExifTool writes run locally. No analytics, crash reporters, or cloud APIs exist in the app. |
| **Archive & CLI Safety** | Path-traversal and injection guards | Rejects ZIP Slip (`enclosed_name`), Tar Slip (`sanitize_tar_path`), and `CR`/`LF`/`NUL` control characters in archive entry paths (`archive.rs`), and validates every newline-delimited argument sent to ExifTool's `-@ -` stdin stream (`processor/exiftool.rs`, `processor/metadata.rs`). |
| **Hardened Desktop Shell** | Restrictive Content Security Policy (CSP) | Production builds enforce a strict CSP (`default-src 'self'; script-src 'self'`) scoped exclusively to bundled assets and Tauri IPC—blocking remote scripts, `eval`, frames, and unauthorized outbound requests (`tauri.conf.json`). External links allow `https://` only (`lib.rs`). |
| **Verified Updates** | Backend-locked, SHA-256 checked updater | The optional GitHub Releases update check can be disabled in **Settings**. Downloads ignore frontend URLs, accept only official GitHub HTTPS release hosts (including across redirects), enforce a 250 MB cap, stream to a unique `.part` file, and verify the SHA-256 digest against `SHA256SUMS.txt` before launching or mounting (`updater.rs`). |
| **Crash & Power-Cut Safety** | Pre-flight checks, enforced config hashes & durable checkpoints | Checks target disk free space before export, enforces `config_hash` matching on resume in the backend, validates checkpoint `dest_rel` entries as safe relative paths inside the canonical output root, propagates checkpoint I/O/sync failures, and automatically respawns crashed ExifTool workers (`checkpoint.rs`, `processor/mod.rs`). |

### What Network Access Exists?

Takeout Studio makes **no network requests during scanning, auditing, deduplication, or export**. The only optional network request is checking the public GitHub Releases API (`api.github.com`) for newer app versions—which you can turn off in **Settings**.

### Verifying Downloads & Building From Source

Release binaries are currently unsigned open-source builds (no paid EV certificate or Apple Developer notarization), so Windows SmartScreen or macOS Gatekeeper may display a warning on first launch. Rather than taking that on trust, you can:

1. **Verify checksums** against `SHA256SUMS.txt` attached to each GitHub Release:
   - **Windows (PowerShell):** `Get-FileHash <installer-file> -Algorithm SHA256`
   - **macOS / Linux:** `shasum -a 256 <file>` or `sha256sum <file>`
2. **Audit the code & CI logs** — every release binary is built publicly via [GitHub Actions](.github/workflows/release.yml) from this repository.
3. **Build locally** yourself using the commands in [Development Setup & Testing](#development-setup--testing).

### Reporting Security Issues

If you discover a security bug, path-validation issue, or data-loss edge case, please open a report on [GitHub Issues](https://github.com/nuweshhh/takeout-studio/issues) (or use GitHub's **Security → Report a vulnerability** advisory if available) without attaching private photos or unredacted personal metadata.

---

## Features

- **Multi-Folder, `.zip` & `.tgz` / `.tar.gz` Direct Streaming (`archive.rs`)**
  - Combine multiple extracted folders (`Takeout`, `Takeout 2`, `Takeout 3`), `.zip` parts, and `.tgz` / `.tar.gz` archives in a single scan—no manual merging or temp-folder extraction.
  - Canonical path normalization (`Takeout/Google Photos/...`) pairs media and JSON sidecars seamlessly across mixed source types.
  - Automatically filters macOS metadata artifacts (`.DS_Store`, `._*` AppleDouble files, and `__MACOSX/`) and rejects paths containing control characters (`\r`, `\n`, `\0`).
  - Per-thread 256 KB buffered `ZipArchive` caching (`ZipCache`) via direct `by_index` lookup prevents double decompression and file-handle leaks.
  - Single-pass sequential `.tgz` / `.tar.gz` streaming with tar-slip sanitization, inline header/magic-byte auditing, JSON sidecar preloading (2 MB cap per sidecar), and a bounded `Condvar` queue handing extracted media straight to the ExifTool worker pool.
- **Power-Cut Resilient Crash-Resume Checkpoints (`checkpoint.rs`, `processor/mod.rs`)**
  - Records each completed file to `.takeout-studio-checkpoint.jsonl` inside the destination folder with its verified destination byte size (`dest_size`) and periodic `sync_data()` disk flushes (plus explicit flush/sync on cancel or shutdown).
  - Propagates checkpoint open, record, flush, and sync failures instead of silently disabling recovery; validates `dest_rel` paths as safe normal relative paths confined to the canonical output root.
  - Enforces `BLAKE3` configuration-hash matching in the backend on resume so mismatched export rules are rejected rather than silently mixed.
  - Offers **Resume export** or **Start fresh** directly on **Export**, supports **Retry failed files** when a matching checkpoint exists, tracks resumed counts in **Done**, and automatically removes the checkpoint file on a clean 100% completion.
- **Offline GPS Timezone Engine (`timezone.rs`)**
  - Uses an embedded `tzf-rs` dataset (`bundled`, protobuf-free) and `chrono-tz` to resolve `(latitude, longitude)` into historical DST-aware IANA timezones completely offline.
  - Configurable modes in **Review**: **GPS → Local fallback** *(default)*, **System local timezone**, or **Keep raw UTC (`+00:00`)**.
  - **Photos:** Writes local wall-clock time to `DateTimeOriginal` / `CreateDate` / `ModifyDate` plus EXIF 2.31 `OffsetTimeOriginal` / `OffsetTimeDigitized` / `OffsetTime`.
  - **QuickTime Videos (`.mp4`, `.mov`, `.m4v`, `.3gp`):** Stores UTC in `QuickTime:CreateDate` / `ModifyDate` / `TrackCreateDate` / `MediaCreateDate` per spec and local time with offset in `Keys:CreationDate`.
  - **OS File Timestamps:** Stamped natively from the true UTC instant (`FileTimes::set_modified` across all platforms + native creation/`birthtime` timestamps on Windows and macOS APFS) to avoid double-offset shifts.
- **Next-Gen Fuzzy Sidecar Matcher & BOM Tolerance (`matcher.rs`, `dates.rs`, `processor/metadata.rs`)**
  - Handles `.json`, `.supplemental-metadata.json`, mid-word truncations (`.suppl.json`, `.supplemental-met.json`, etc.), `(N)` duplicate counter swaps, localized `-edited`/`-EFFECTS` inheritance (`-bearbeitet`, `-modifié`, `-editado`, `-edytowano`, etc.), Live Photo `.MP4`/`.MOV` → `.HEIC`/`.JPG` pairing, and localized `Trash`/`Bin` detection.
  - Strips leading UTF-8 BOMs (`\u{feff}`) so JSON sidecars saved or edited by external tools parse cleanly.
- **Archive Health Audit, EXIF Preservation & Magic-Byte Repair (`archive.rs`, `dates.rs`, `processor/mod.rs`)**
  - **Camera EXIF Preservation:** When a file lacks a Google JSON sidecar and `parse_filename` or `use_folder_year` is selected, existing valid embedded camera EXIF dates are preserved intact.
  - **Wrong Extension Auto-Fixer:** Detects `PNG`/`WebP`/`HEIC`-as-`.JPG` and `MP4`-as-`.MOV` via `infer` magic bytes and renames exported copies before ExifTool writes metadata.
  - **Corrupted & Suspicious Date Audit:** Flags 0-byte/unreadable files and impossible timestamps (`1970` Unix epoch or future years) in **Review** with configurable fallback rules and searchable file lists.
  - **Existing Camera EXIF Check:** Reads embedded EXIF headers and `OffsetTimeOriginal` (`0x9011`) in pure Rust (`kamadak-exif`) to identify missing-JSON photos that already contain valid camera dates.
- **High-Throughput Metadata Engine & Smart EXIF Skip (`processor/`)**
  - **Single-Pass Folder Exports (`exiftool -o <dest>`):** Eliminates redundant copy-then-rewrite passes on disk folders (with automatic `fs::copy` fallback if ExifTool skips an unsupported format or an extension rename is needed).
  - **Smart EXIF Skip:** Skips ExifTool when embedded EXIF date, offset (if requested), and GPS already match Takeout metadata and no description/favorites/people tags need writing—stamping OS file times natively in Rust.
  - **Disk-Aware Worker Scaling & Crash Recovery:** Uses symlink-safe mount detection and `sysinfo::DiskKind` to auto-scale `2–8` persistent `exiftool -stay_open True` workers with Largest-First (LPT) scheduling on SSD/NVMe, or throttle to `2` sequential workers on HDDs to prevent seek thrashing. Automatically respawns a worker if an unexpected ExifTool crash occurs mid-export.
  - Native `serde_json` parsing with Null Island (`0.0, 0.0`) GPS guard, directory creation caching, optional Favorites (`XMP:Rating=5`) and People tags (`XMP:Subject`), and silent execution (`CREATE_NO_WINDOW` on Windows).
- **Output Organization, Album Hardlinks & Live Telemetry (`processor/output.rs`, `ProcessExportScreen.tsx`)**
  - **Folder Layouts:** Preserve Takeout folders, organize chronologically by `YYYY/MM` (+ `Unknown Date/`), or Flat export with collision-safe `_1`, `_2` renaming.
  - **Album Handling:** *Keep albums separate*, ***Link albums (0 extra space)*** (exports each file once into the timeline, writes EXIF first, then creates filesystem hardlinks in `Albums/<Name>/` with automatic copy fallback on FAT32/exFAT), *Merge into timeline*, or *Skip album folders*.
  - **Work-Weighted Telemetry:** Combines file size with a 1.5 MB per-file overhead model for steady percentages and realistic ETAs across mixed photo/video archives (with an `Estimating...` warmup), throttled emits, dedicated running progress view, and per-session **Cancel**.
- **Cross-Platform Desktop Experience, Polish & Verified Updates (`src/api/`, `updater.rs`, `Titlebar.tsx`)**
  - Native builds for **Windows x64** (frameless titlebar + bundled `exiftool.exe`), **macOS Apple Silicon & Intel** (native Overlay titlebar + bundled pure-Perl ExifTool via `/usr/bin/perl`), and **Linux x64** (native window chrome).
  - 4-step guided workflow (**Sources → Review → Export → Done**) with flat surfaces, high-contrast themes (**Monochrome**, **Warm Stone**, **Soft Clay**, **Ash Sage**) in Light/Dark mode, native drag-and-drop overlay, keyboard shortcuts (`Ctrl/⌘+O`, `Ctrl/⌘+Shift+O`, `Ctrl/⌘+Enter`, `Ctrl/⌘+1..4`, `Ctrl/⌘+,`, `Delete`), right-click context menus, completion toasts, unread **Done** badge, `localStorage` preference persistence, and **Technical details** disclosure in **Settings**.
  - SHA-256 verified GitHub Releases updater that selects the matching OS/architecture asset (`.exe`/`.msi`, `aarch64`/`x64` `.dmg`, `.AppImage`/`.deb`), with auto-check toggle and formatted Markdown changelog modal.

---

## Workflow at a Glance

Takeout Studio enforces a strict separation between **read-only analysis** and **file execution** across four guided stages:

```mermaid
flowchart LR
    A["1. Sources<br/>Add folder(s), .zip,<br/>or .tgz / .tar.gz"] --> B["Analyze<br/>Cross-source index, fuzzy match,<br/>magic-byte & BLAKE3 audit"]
    B --> C["2. Review<br/>Timezone mode, file lists<br/>& confirmation gate"]
    C --> D["3. Export<br/>Overlap guard, ExifTool pool,<br/>checkpoints, hardlinks & progress"]
    D --> E["4. Done<br/>Counts, hardlinks, resumed,<br/>error log & open folder"]
```

| 1. Sources | 2. Review |
| :---: | :---: |
| ![Sources](docs/screenshots/import.png) | ![Review](docs/screenshots/review.png) |
| *Add extracted folder(s), `.zip`, or `.tgz` / `.tar.gz` archives and inspect scan metrics* | *Configure timezone conversion, flagged files & audit rules* |

| 3. Export | 4. Done |
| :---: | :---: |
| ![Export](docs/screenshots/export.png) | ![Done](docs/screenshots/reports.png) |
| *Output layout, checkpoints, album hardlinks, live progress & Cancel* | *Verify results, album hardlink/resumed counts, per-file errors, JSON log & open folder* |

---

## Installation

Download the latest installer for your platform from [GitHub Releases](https://github.com/nuweshhh/takeout-studio/releases/latest) (each release includes `SHA256SUMS.txt` for integrity verification):

### Windows (Windows 10 / 11 x64)
- **NSIS Installer (Recommended):** `Takeout Studio_0.7.1_x64-setup.exe`
- **MSI Package:** `Takeout Studio_0.7.1_x64_en-US.msi`
- **ExifTool:** Bundled automatically inside the installer—no separate setup required.
- *SmartScreen Note:* Because installers are not yet EV code-signed, Windows Defender SmartScreen may prompt on first run. Click **More info → Run anyway**.

### macOS (macOS 12+ — Apple Silicon & Intel)
- **Apple Silicon (M1/M2/M3/M4+):** `Takeout Studio_0.7.1_aarch64.dmg`
- **Intel:** `Takeout Studio_0.7.1_x64.dmg`
- **ExifTool:** Pure-Perl ExifTool is bundled automatically inside `Takeout Studio.app` and runs via macOS's built-in `/usr/bin/perl`—no Homebrew setup required (with automatic fallback to `/opt/homebrew/bin/exiftool`, `/usr/local/bin/exiftool`, and `PATH`).
- *Gatekeeper Note:* Because macOS builds are currently unsigned, open Terminal once after moving the app to Applications and run:
  ```bash
  xattr -cr "/Applications/Takeout Studio.app"
  ```

### Linux (x64)
- **AppImage:** `Takeout Studio_0.7.1_amd64.AppImage` *(make executable with `chmod +x`)*
- **Debian / Ubuntu:** `Takeout Studio_0.7.1_amd64.deb`
- **ExifTool:** Install via your distribution's package manager (e.g., `sudo apt install libimage-exiftool-perl` on Debian/Ubuntu or `sudo dnf install perl-Image-ExifTool` on Fedora).

### Uninstallation
- **Windows:** **Settings → Apps → Installed apps → Takeout Studio**.
- **macOS:** Drag **Takeout Studio.app** from Applications to Trash.
- **Linux:** Delete the `.AppImage` or run `sudo apt remove takeout-studio`.

Uninstalling never touches your source Takeout archives or exported photo libraries.

---

## Getting Started

1. **Launch Takeout Studio** on **1. Sources** (or drag and drop folders/archives directly onto the window).
2. Click **Add archives** (`Ctrl/⌘+O`) and/or **Add folder** (`Ctrl/⌘+Shift+O`), then click **Analyze sources** (`Ctrl/⌘+Enter`) to inspect totals and audit counts inline.
3. Click **Review findings** to open **2. Review**, choose your **Timestamp timezone conversion** mode (`GPS → Local fallback`, `System local`, or `UTC`), inspect flagged file lists, configure rules, and click **Confirm and continue**.
4. On **3. Export**, choose a separate destination folder, pick your **Folder structure** (`Preserve`, `YYYY/MM`, or `Flat`) and **Album handling** (including **Link albums (0 extra space)**), verify pre-flight checks (or choose **Resume export** if a matching checkpoint is detected), and start the export.
5. On **4. Done**, review exported/resumed/hardlinked counts, retry failed files if needed, copy or save `takeout-studio-report.json`, open the destination folder, or click **Start new archive**.

---

## Technology Stack

| Layer | Technology | Role |
| :--- | :--- | :--- |
| **Desktop Framework** | [Tauri v2](https://v2.tauri.app/) | Cross-platform desktop shell, hardened CSP, IPC bridge, dialog plugin, and NSIS/MSI/DMG/AppImage/DEB bundling |
| **Frontend** | React, TypeScript, Vite | Component UI, strict typing, thin `src/api/` IPC layer, and fast dev/production bundling |
| **Styling & Icons** | Tailwind CSS v4, `lucide-react` | Flat theme tokens, subtle overlay glass, 4 themes, light/dark modes, and iconography |
| **State Management** | Zustand (`useWorkspaceStore`) | Tracks navigation, scan summaries, review/timezone rules, output modes, reports, toasts, and updater state |
| **Backend** | Rust (`src-tauri`) | Virtual multi-source indexing, parallel scanning, hashing, timezone conversion, durable checkpointing, and worker pool orchestration |
| **Core Crates** | `tzf-rs`, `chrono-tz`, `flate2`, `tar`, `zip`, `infer`, `jwalk`, `blake3`, `sha2`, `rayon`, `kamadak-exif`, `chrono`, `regex`, `sysinfo`, `reqwest`, `semver` | Offline GPS-to-IANA lookup, `.tgz`/`.tar.gz` & `.zip` streaming, magic-byte detection, parallel I/O, cryptographic dedup & SHA-256 updater verification, EXIF header/offset checks, date parsing, disk-kind/space checks, and GitHub update checks |
| **Metadata Engine** | [ExifTool](https://exiftool.org/) | Disk-aware parallel persistent `-stay_open` workers with automatic crash respawn for writing EXIF, QuickTime, GPS, offset, and XMP tags |

---

## Architecture

Takeout Studio cleanly separates presentation (React/TypeScript in the WebView) from archive I/O, timezone math, checkpointing, and metadata execution (Rust backend).

```mermaid
flowchart TB
    subgraph Frontend["Frontend (React + TypeScript + Tailwind v4)"]
        UI["Screens & Shell<br/>Sources · Review · Export · Done · Settings · UpdateModal"]
        API["src/api/<br/>scanner · processor · updater · system · events"]
        Store["Zustand Store<br/>scanSummary · decisions · processReport · toast · theme"]
        UI <--> Store
        Store --> API
        UI --> API
    end

    subgraph IPC["Tauri v2 IPC Bridge (Strict CSP)"]
        Cmds["Commands:<br/>scan_takeout · check_preflight · start_export · cancel_export<br/>check_for_update · install_update · open_folder · open_url"]
        Events["Events:<br/>process-progress (current, total, bytesProcessed, totalBytes,<br/>percent, filesPerSec, mbPerSec, etaSeconds)"]
    end

    subgraph Backend["Rust Core (src-tauri/src)"]
        Archive["archive.rs<br/>Multi-folder / ZIP / TGZ virtual layer + junk & control-char filter + infer"]
        Scanner["scanner.rs<br/>Parallel audit, source modes & TGZ single-pass preload"]
        Matcher["matcher.rs<br/>5-pass UTF-8-safe fuzzy JSON matcher"]
        Dates["dates.rs<br/>kamadak-exif (+ OffsetTimeOriginal) · regex · BOM strip"]
        Timezone["timezone.rs<br/>Offline GPS → IANA + DST (tzf-rs + chrono-tz)"]
        Dedup["dedup.rs<br/>3-stage BLAKE3 dedup & canonical album groups"]
        Checkpoint["checkpoint.rs<br/>Synced JSONL crash recovery, path checks & BLAKE3 config hash"]
        Processor["processor/<br/>mod · cancel · paths · metadata · exiftool · output · queue · progress"]
        Updater["updater.rs<br/>Backend-locked GitHub Releases updater with SHA256SUMS.txt verification"]
    end

    Exif["Parallel ExifTool Pool (2–8 SSD / 2 HDD · auto-respawn)<br/>exiftool -stay_open True -charset utf8 -@ -"]

    API -->|invoke| Cmds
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
    Processor --> Checkpoint
    Processor -->|stdin| Exif
    Exif -->|stdout| Processor
    Processor -->|emit| Events
    Events --> UI
```

### Key Architectural Boundaries

- **Frontend responsibilities:** Workflow navigation, multi-source picking and drag-and-drop, theme/mode switching, displaying scan metrics and flagged file lists, capturing timezone/review/album/resume rules, rendering work-weighted live telemetry, and presenting the changelog modal via the thin `src/api/` layer.
- **Backend responsibilities:** Canonical path normalization and overlap guarding across folders, `.zip`, and `.tgz` archives, single-active-export session locking, macOS metadata/control-char filtering, single-pass `.tgz` streaming via bounded `Condvar` handoff, cross-source sidecar matching with BOM stripping, camera-EXIF preservation on fallback rules, offline GPS-to-IANA timezone resolution, 3-stage `BLAKE3` deduplication, Smart EXIF Skip, native Windows & macOS APFS file timestamps, synced JSONL crash-resume checkpoints with `config_hash` and safe relative-path validation, post-write album hardlinking, disk-aware ExifTool pool orchestration, and SHA-256 verified GitHub Release updates.
- **IPC contracts:**
  - `scan_takeout({ path?, paths? })` → Returns `ScanSummary` (counts, sizes, `sourceMode`, and all flagged file lists).
  - `check_preflight({ sourcePaths?, outputPath, decisions? })` → Returns `PreflightInfo` (`availableBytes`, `exiftoolAvailable`, `overlapError`, and optional `checkpoint` status with `completedCount` and `configMatches`).
  - `start_export({ sourcePath?, sourcePaths?, outputPath, decisions, resume? })` → Enforces a single active export session, streams throttled `process-progress` events via `ProgressSink`, and returns `ProcessReport` (including `hardlinksCreated` and `resumedCount`).
  - `cancel_export()` → Signals the active session's `CancelToken` via `ExportCancelState` so reader threads and ExifTool workers shut down cleanly while flushing the checkpoint to disk.
  - `check_for_update()` / `install_update()` → Queries GitHub Releases API, locks the verified platform asset + `SHA256SUMS.txt` URL in Rust managed state (`VerifiedUpdateState`), streams with a 250 MB cap to a unique `.part` file, verifies SHA-256, and launches/mounts natively (saving `.dmg` to `~/Downloads` on macOS).

---

## Project Structure

```text
takeout-studio/
├── .github/
│   └── workflows/
│       ├── ci.yml                      # Cross-platform CI (fmt, clippy, build, tests + ExifTool)
│       └── release.yml                 # Tag-triggered (v*) release matrix + SHA256SUMS.txt generator
├── docs/
│   └── screenshots/                    # README application screenshots
├── public/
│   └── icon.png                        # Titlebar icon asset
├── src/
│   ├── api/                            # Centralized Tauri invoke/listen wrappers
│   │   ├── events.ts
│   │   ├── index.ts
│   │   ├── processor.ts
│   │   ├── scanner.ts
│   │   ├── system.ts
│   │   └── updater.ts
│   ├── components/
│   │   ├── shell/
│   │   │   ├── Titlebar.tsx            # Frameless titlebar (Windows), Overlay bar (macOS), native (Linux)
│   │   │   └── Sidebar.tsx             # 4-step workflow navigation, status & unread Done badge
│   │   ├── ui/                         # PageFrame, Dialog, Toast, ContextMenu, RadioGroup, etc.
│   │   └── UpdateModal.tsx             # Formatted Markdown changelog & verified update modal
│   ├── screens/
│   │   ├── ImportAnalyzeScreen.tsx     # Sources (import, drag-drop, scan & summary)
│   │   ├── ReviewScreen.tsx            # Two-pane findings, rules & file inspector
│   │   ├── ProcessExportScreen.tsx     # Destination, preflight, checkpoints, hardlinks & progress
│   │   ├── ReportsScreen.tsx           # Done summary, hardlinks, resumed, retry, JSON log & reset
│   │   └── SettingsScreen.tsx          # Themes, updates, privacy, about & technical details
│   ├── store/
│   │   └── useWorkspaceStore.ts        # Zustand workspace, session locks & persistence
│   ├── styles/
│   │   ├── app.css
│   │   └── tokens.css
│   ├── utils/
│   │   └── format.ts
│   └── App.tsx                         # Shell layout, drag-drop, shortcuts, toast & routing
├── src-tauri/
│   ├── icons/                          # Generated .ico, .icns, and .png app icons
│   ├── resources/                      # Bundled Windows exiftool.exe & notices (macOS Perl ExifTool fetched in CI)
│   ├── src/
│   │   ├── processor/
│   │   │   ├── mod.rs                  # Export orchestration, resume hash check & worker pool
│   │   │   ├── cancel.rs               # Per-session CancelToken, single-session lock & SessionGuard
│   │   │   ├── paths.rs                # Overlap guard, symlink-safe disk mounts & OS/APFS file times
│   │   │   ├── metadata.rs             # Takeout JSON parsing, fallback EXIF guard & Smart Skip
│   │   │   ├── exiftool.rs             # Persistent -stay_open workers, arg validation & crash respawn
│   │   │   ├── output.rs               # Destination layout, collision-safe naming & album hardlinks
│   │   │   ├── queue.rs                # Bounded deadlock-free Condvar queue for .tgz handoff
│   │   │   └── progress.rs             # ProgressSink trait & work-weighted throttled ETA telemetry
│   │   ├── lib.rs                      # Tauri command registration, managed state & OS-native openers
│   │   ├── models.rs                   # Shared Serde structs for IPC payloads
│   │   ├── archive.rs                  # Multi-folder / ZIP / TGZ layer, junk/control-char filter & infer
│   │   ├── checkpoint.rs               # Synced JSONL crash-resume, path checks & BLAKE3 config hash
│   │   ├── scanner.rs                  # Parallel archive scanner & health auditor
│   │   ├── matcher.rs                  # 5-pass fuzzy JSON sidecar matcher & Trash detection
│   │   ├── dates.rs                    # kamadak-exif (+ OffsetTimeOriginal), regex & BOM strip
│   │   ├── timezone.rs                 # Offline GPS-to-IANA + DST lookup (tzf-rs + chrono-tz)
│   │   ├── dedup.rs                    # 3-stage BLAKE3 dedup & canonical album group selection
│   │   ├── updater.rs                  # Backend-locked GitHub Releases updater with SHA-256 verification
│   │   └── tests.rs                    # Unit, security, resume, EXIF preservation & E2E export tests
│   ├── Cargo.toml                      # Rust dependencies
│   ├── tauri.conf.json                 # Base cross-platform Tauri config & production CSP
│   ├── tauri.windows.conf.json         # Windows-specific Mica frameless window & ExifTool bundle
│   └── tauri.macos.conf.json           # macOS Overlay titlebar & pure-Perl ExifTool resource config
├── .gitattributes                      # Linguist rules for vendored ExifTool resources
├── LICENSE                             # MIT License
├── package.json                        # Frontend scripts & dependencies
└── README.md
```

---

## Development Setup & Testing

### Prerequisites

- **Node.js** (LTS) and **npm**
- **Rust toolchain** (`rustup`, `cargo` — Rust 1.85+ for Edition 2024)
- **Platform build tools:**
  - **Windows:** Microsoft C++ Build Tools + WebView2. Place `exiftool.exe` and `exiftool_files/` in `src-tauri/resources/` (or on `PATH`).
  - **macOS:** Xcode Command Line Tools (`xcode-select --install`). Optional for local dev: `brew install exiftool` (release/CI builds fetch and bundle pure-Perl ExifTool automatically).
  - **Linux (Ubuntu/Debian):** `sudo apt-get install -y libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libimage-exiftool-perl`.

### Commands

```bash
# 1. Clone and install frontend dependencies
git clone https://github.com/nuweshhh/takeout-studio.git
cd takeout-studio
npm install

# 2. Run Rust formatting, Clippy, and unit/integration tests
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml

# 3. Build frontend & run in development mode
npm run build
npm run tauri dev

# 4. Build standalone installers for your current OS
npm run tauri build
```

### Continuous Integration & Releases

- **[`.github/workflows/ci.yml`](.github/workflows/ci.yml):** Runs `npm run build`, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` across `windows-latest`, `macos-15`, and `ubuntu-22.04` (with `libimage-exiftool-perl` on Linux) on code pushes and pull requests to `main`.
- **[`.github/workflows/release.yml`](.github/workflows/release.yml):** Triggered by pushing a `v*` tag; builds Windows (`.exe`, `.msi`), macOS (`aarch64` & `x64` `.dmg` with bundled pure-Perl ExifTool), and Linux (`.AppImage`, `.deb`) bundles automatically, then generates and attaches `SHA256SUMS.txt` to the draft GitHub Release.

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
- **OS File Times (Smart EXIF Skip / Fallback & macOS APFS):** Stamps OS modification times across all platforms and native creation (`birthtime`) timestamps on Windows and macOS APFS from the true UTC Unix instant.

### Known Limitations

- **External ExifTool on Linux:** Windows and macOS release builds bundle ExifTool automatically; Linux users install ExifTool once via their distribution's package manager (`libimage-exiftool-perl` / `perl-Image-ExifTool`).
- **Container format constraints:** ExifTool's ability to embed specific EXIF/GPS/offset tags varies by container format (for example, `.gif` or `.webm` do not support all standard EXIF tags).
- **Hardlink filesystem support:** Zero-space album hardlinks require a hardlink-capable filesystem on the destination drive (NTFS on Windows, APFS on macOS, ext4/btrfs on Linux); on FAT32 or exFAT destinations, Takeout Studio automatically falls back to standard file copies.
- **Unsigned binaries:** Releases are not yet EV code-signed or Apple notarized, so Windows SmartScreen or macOS Gatekeeper may prompt on first launch.

---

## Troubleshooting and FAQ

**Does Takeout Studio upload my photos or GPS coordinates to the internet?**
No. Scanning, deduplication, extraction, offline GPS-to-timezone lookup (`tzf-rs`), and EXIF writing all run locally offline. The only optional network call is the GitHub Releases update check, which you can disable in **Settings**.

**Can I mix multiple extracted folders, `.zip`, and `.tgz` archives in one run?**
Yes. On **Sources**, use **Add archives** and **Add folder** (or drag and drop) to combine any mix of Takeout folders (`Takeout`, `Takeout 2`), `.zip`, and `.tgz` / `.tar.gz` archives. Paths are normalized internally so JSON sidecars match across source boundaries.

**What happens if a large export is cancelled or my computer shuts down halfway through?**
Takeout Studio writes a synced `.takeout-studio-checkpoint.jsonl` file in your destination folder as each file finishes, recording each exported file's verified byte size and validating safe relative paths. Re-open Takeout Studio, select the same sources and destination folder, and click **Resume export** to skip all intact files already on disk. If export settings changed, the backend rejects mismatched resume requests so you can start fresh or restore the matching configuration.

**How does Takeout Studio handle existing camera EXIF dates when there is no JSON sidecar?**
When **Parse date from filename** or **Fallback to folder year** is selected for files without a Google JSON sidecar, Takeout Studio preserves any existing valid embedded camera EXIF date and only applies the fallback to files that lack one.

**How does Takeout Studio handle UTC vs. local timezones?**
By default (**GPS → Local fallback** in **Review**), Takeout Studio resolves each geotagged item's coordinates offline to its IANA timezone with historical DST, writing local wall-clock time + `OffsetTimeOriginal` to photos, UTC + `Keys:CreationDate` to QuickTime videos, and the true UTC instant to OS file times. Photos without GPS fall back to your system's local timezone (or you can force **System local** or **UTC**).

**How do Album Hardlinks work, and what if my drive is exFAT?**
With **Link albums (0 extra space)** enabled in **Export**, each duplicate photo is exported once to your `YYYY/MM` or flat timeline, metadata is written first, and then hardlinks are created in `Albums/<Name>/` pointing to the exact same file on disk. If the destination filesystem does not support hardlinks (such as FAT32 or exFAT), it automatically falls back to copying.

**Do I need to install ExifTool separately?**
No on **Windows** and **macOS**—release installers bundle ExifTool automatically (running via `/usr/bin/perl` on macOS). On **Linux**, install ExifTool once via your package manager (`sudo apt install libimage-exiftool-perl` on Debian/Ubuntu), then re-select your destination folder to re-run the pre-flight check.

**Why did Takeout Studio flag files under "Wrong file extensions"?**
Apps like WhatsApp or older Google Photos exports sometimes save PNG, WebP, or HEIC files with a `.jpg` extension. ExifTool refuses to write metadata when the extension disagrees with the binary file header. Keeping **Auto-fix wrong extensions** enabled renames exported copies to their true extension before writing metadata.

---

## Contributing

Contributions, bug reports, and feature suggestions are welcome:

1. **Bug Reports & Feature Requests:** Open an issue on [GitHub](https://github.com/nuweshhh/takeout-studio/issues) with your OS version, steps to reproduce, and (if relevant) a redacted `takeout-studio-report.json`.
2. **Pull Requests:**
   - Fork the repository and create a focused branch.
   - Follow existing conventions: TypeScript functional components with Tailwind v4 theme variables (`var(--...)`) and `src/api/` wrappers on the frontend, and idiomatic Rust modules in `src-tauri/src/` on the backend.
   - Verify locally with `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check`, `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `npm run build` before opening a PR.

---

## License and Acknowledgements

### License

- **Takeout Studio source code:** Licensed under the [MIT License](LICENSE).
- **Slint GUI port (`native/`):** By Loki Δ∇∆ ([LokiAnomaly](https://github.com/LokiAnomaly/takeout-studio)), licensed under [GPL-3.0-or-later](native/LICENSE). It compiles the MIT-licensed engine from `src-tauri/`. See the [Slint port README](native/README.md).
- **Bundled ExifTool (Windows & macOS):** Release builds bundle [ExifTool](https://exiftool.org/) by Phil Harvey, dual-licensed under the GNU GPL (v1 or later) and the Artistic License (same terms as Perl). See `src-tauri/resources/THIRD-PARTY-LICENSES.txt` for details.

### Author & Acknowledgements

- Created by **Anshuman Tripathy** ([@nuweshhh](https://github.com/nuweshhh))
- Powered by [Tauri](https://v2.tauri.app/), [ExifTool](https://exiftool.org/) by Phil Harvey, [tzf-rs](https://crates.io/crates/tzf-rs), [chrono-tz](https://crates.io/crates/chrono-tz), [flate2](https://crates.io/crates/flate2), [tar](https://crates.io/crates/tar), [zip](https://crates.io/crates/zip), [infer](https://crates.io/crates/infer), [jwalk](https://crates.io/crates/jwalk), [BLAKE3](https://crates.io/crates/blake3), [Rayon](https://crates.io/crates/rayon), [sysinfo](https://crates.io/crates/sysinfo), [kamadak-exif](https://crates.io/crates/kamadak-exif), [Tailwind CSS](https://tailwindcss.com/), and [Lucide](https://lucide.dev/).