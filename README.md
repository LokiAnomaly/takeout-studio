<div align="center">
  <img src="src-tauri/icons/128x128.png" alt="Takeout Studio icon" width="84" height="84" />
  <h1>Takeout Studio</h1>
  <p><strong>Restore Google Photos Takeout metadata, remove duplicates, and export a clean library—offline on Windows.</strong></p>

  <p>
    <img src="https://img.shields.io/badge/v0.2.0-111111?style=flat-square" alt="Version 0.2.0" />
    <img src="https://img.shields.io/badge/Windows%20x64-111111?style=flat-square" alt="Windows x64" />
    <img src="https://img.shields.io/badge/Tauri%20v2%20%2B%20Rust-111111?style=flat-square" alt="Tauri v2 + Rust" />
    <img src="https://img.shields.io/badge/100%25%20Offline-111111?style=flat-square" alt="100% Offline" />
    <img src="https://img.shields.io/badge/License-MIT-111111?style=flat-square" alt="MIT License" />
  </p>
</div>

<br />

![Takeout Studio Overview](docs/screenshots/overview.png)

---

## How It Differs from Other Tools

Most Google Takeout fixers are either command-line scripts that run blindly on your files or paid utilities that hide what they're doing. Takeout Studio is built around **visibility, accuracy, and safety first**:

| | Typical CLI Scripts | Paid / Black-Box Tools | **Takeout Studio** |
| :--- | :--- | :--- | :--- |
| **Interface** | Terminal flags & config files | GUI, often cluttered or dated | Clean native desktop UI with 4 themes & Light/Dark mode |
| **Before touching files** | Runs immediately | Limited preview | **Dedicated Review Queue** with exact flagged file lists & existing-EXIF detection |
| **Source safety** | Often modifies files in place | Varies | **Strictly read-only source**; exports to a separate folder |
| **Metadata engine** | Manual ExifTool setup | Proprietary / closed | **Bundled parallel ExifTool pool** (`-stay_open`), Null Island GPS guard & video QuickTime tags |
| **Duplicate detection** | Filename-based or none | Basic | **Size-filtered `BLAKE3`** parallel byte-exact hashing |
| **Cost & privacy** | Free, local | Paid / subscription | **Free, open-source, 100% local processing** |

---

## Key Features

- **Next-Gen Fuzzy JSON Matching** — Handles `.supplemental-metadata.json` and all mid-word truncations (`.suppl.json`, `.supplemental-met.json`), `(1)` duplicate swaps, localized `-edited` / `-EFFECTS` copies, Live Photo `.MP4`/`.MOV` pairing, and automatic `Trash`/`Bin` filtering.
- **Smart Parallel Metadata Restoration** — Parses JSON natively in Rust and writes via up to 4 silent `exiftool -stay_open` workers: restores EXIF & Windows `FileCreateDate`/`FileModifyDate`, QuickTime video dates & `Keys:GPSCoordinates`, guards against `0.0, 0.0` ("Null Island") GPS writes, and optionally preserves Favorites (`XMP:Rating=5`) and People tags (`XMP:Subject`).
- **Existing-EXIF Detection & Date Fallbacks** — Checks missing-JSON photos for embedded camera EXIF in pure Rust (`kamadak-exif`) during scanning, and recovers dates from `IMG_`, `PXL_`, `VID_`, `Screenshot_`, and WhatsApp filenames or parent folder years.
- **Flexible Output Organization** — Export while preserving Takeout folders, sort cleanly into `YYYY/MM` (+ `Unknown Date/`), or flatten into a single directory with collision-safe renaming and smart album handling (*Keep separate*, *Merge into timeline*, or *Skip albums*).
- **Byte-Level Deduplication & Export Control** — Size-filtered parallel `BLAKE3` deduplication, pre-flight disk-space checks, live `files/sec` + ETA telemetry, graceful **Cancel** mid-export, and a built-in GitHub Releases updater.
- **Editorial Desktop UI** — Frameless Windows titlebar, Liquid Glass surfaces, and 4 curated themes (*Monochrome*, *Warm Stone*, *Soft Clay*, *Ash Sage*).

---

## Workflow at a Glance

| 1. Import | 2. Analyze |
| :---: | :---: |
| ![Import](docs/screenshots/import.png) | ![Analyze](docs/screenshots/analysed.png) |
| *Select an extracted Takeout folder (read-only)* | *Parallel scan, fuzzy JSON match, EXIF check & BLAKE3 dedup* |

| 3. Review | 4. Process & Export |
| :---: | :---: |
| ![Review](docs/screenshots/review.png) | ![Export](docs/screenshots/export.png) |
| *Inspect flagged files, Trash & metadata extras* | *Output layout, parallel EXIF workers, live ETA & Cancel* |

![Reports](docs/screenshots/reports.png)
*5. Verify results, inspect any per-file errors, save a JSON report, or open the output folder in Explorer.*

---

## Quick Start

### End Users (Windows 10 / 11 x64)
1. Extract your Google Takeout `.zip` archives into a single folder (e.g., `D:\Takeout`).
2. Download and run the latest **Takeout Studio** installer from [Releases](https://github.com/nuweshhh/takeout-studio/releases/latest) (`Takeout Studio_0.2.0_x64-setup.exe` or `.msi`).
3. Follow the 5-step bar: **Import → Analyze → Review → Process → Reports**.

### Build from Source

Requires **Node.js (LTS)**, **Rust**, and **Windows C++ Build Tools / WebView2**.

```powershell
git clone [https://github.com/nuweshhh/takeout-studio.git](https://github.com/nuweshhh/takeout-studio.git)
cd takeout-studio
npm install
npm run tauri dev      # Run locally
npm run tauri build    # Build NSIS (.exe) and MSI (.msi) installers
```

*(To bundle ExifTool into release builds, place `exiftool.exe` and `exiftool_files/` inside `src-tauri/resources/`.)*

---

<details>
<summary><strong>Tech Stack, Supported Formats & Current Limitations</strong></summary>

<br />

- **Stack:** Tauri v2, React, TypeScript, Tailwind CSS v4, Zustand, Rust (`jwalk`, `blake3`, `rayon`, `sysinfo`, `chrono`, `regex`, `kamadak-exif`, `reqwest`, `semver`), ExifTool.
- **Images:** `.jpg`, `.jpeg`, `.png`, `.heic`, `.heif`, `.webp`, `.gif`, `.bmp`, `.tif`, `.tiff`, `.dng`, `.raw`
- **Videos:** `.mp4`, `.mov`, `.m4v`, `.mkv`, `.avi`, `.webm`, `.3gp`, `.mts`, `.wmv`
- **Current Limitations (`v0.2.0`):**
  - Windows x64 only.
  - Requires extracted Takeout folders (direct multi-`.zip` import is planned for `v0.3.0`).
  - All photo/video processing is 100% offline; the only optional network request is the GitHub Releases update check (configurable in **Settings → App Updates**).

</details>

---

## License & Acknowledgements

### License

- **Takeout Studio source code:** Licensed under the [MIT License](LICENSE).
- **Bundled ExifTool binary:** Release builds bundle [ExifTool](https://exiftool.org/) by Phil Harvey, which is dual-licensed under the GNU GPL (v1 or later) and the Artistic License (same terms as Perl). See `src-tauri/resources/THIRD-PARTY-LICENSES.txt` for details.

### Author & Acknowledgements

- Created by **Anshuman Tripathy** ([@nuweshhh](https://github.com/nuweshhh))
- Powered by [Tauri](https://v2.tauri.app/), [ExifTool](https://exiftool.org/) by Phil Harvey, [jwalk](https://crates.io/crates/jwalk), [BLAKE3](https://crates.io/crates/blake3), [Rayon](https://crates.io/crates/rayon), [sysinfo](https://crates.io/crates/sysinfo), [kamadak-exif](https://crates.io/crates/kamadak-exif), [Tailwind CSS](https://tailwindcss.com/), and [Lucide](https://lucide.dev/).