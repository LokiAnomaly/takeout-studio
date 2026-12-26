<div align="center">
  <img src="src-tauri/icons/128x128.png" alt="Takeout Studio icon" width="84" height="84" />
  <h1>Takeout Studio</h1>
  <p><strong>Restore Google Photos Takeout metadata, remove duplicates, and export a clean library—offline on Windows.</strong></p>

  <p>
    <img src="https://img.shields.io/badge/v0.1.0-111111?style=flat-square" alt="Version 0.1.0" />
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

Most Google Takeout fixers are either command-line scripts that run blindly on your files or paid utilities that hide what they're doing. Takeout Studio is built around **visibility and safety first**:

| | Typical CLI Scripts | Paid / Black-Box Tools | **Takeout Studio** |
| :--- | :--- | :--- | :--- |
| **Interface** | Terminal flags & config files | GUI, often cluttered or dated | Clean native desktop UI with 4 themes & Light/Dark mode |
| **Before touching files** | Runs immediately | Limited preview | **Dedicated Review Queue** with exact flagged file lists |
| **Source safety** | Often modifies files in place | Varies | **Strictly read-only source**; exports to a separate folder |
| **Metadata engine** | Manual ExifTool setup | Proprietary / closed | **Bundled ExifTool** running silently (`-stay_open`) |
| **Duplicate detection** | Filename-based or none | Basic | **Byte-exact `BLAKE3`** parallel hashing |
| **Cost & privacy** | Free, local | Paid / subscription | **Free, open-source, 100% offline** |

---

## Key Features

- **Multi-Pass Fuzzy JSON Matching** — Pairs photos and videos with their `.json` sidecars even when Google truncates filenames at ~46 characters, swaps `(1)` duplicate suffixes, or appends `-edited`.
- **Silent ExifTool Restoration** — Writes `DateTimeOriginal`, `FileModifyDate`, GPS coordinates, and descriptions back into exported copies via a persistent `exiftool -stay_open` worker with zero console flashes.
- **Byte-Level Deduplication** — Uses parallel `BLAKE3` hashing to catch exact album duplicates without risking false positives.
- **Pre-Flight Safety Checks** — Verifies destination drive space (`sysinfo`) and ExifTool availability before copying a single file.
- **Interactive Review & Audit Reports** — Inspect missing-metadata, duplicate, and ambiguous items before export, then save a `takeout-studio-report.json` log when finished.
- **Editorial Desktop UI** — Frameless Windows titlebar, Liquid Glass surfaces, and 4 curated themes (*Monochrome*, *Warm Stone*, *Soft Clay*, *Ash Sage*).

---

## Workflow at a Glance

| 1. Import | 2. Analyze |
| :---: | :---: |
| ![Import](docs/screenshots/import.png) | ![Analyze](docs/screenshots/analysed.png) |
| *Select an extracted Takeout folder (read-only)* | *Parallel scan, fuzzy JSON match & BLAKE3 dedup* |

| 3. Review | 4. Process & Export |
| :---: | :---: |
| ![Review](docs/screenshots/review.png) | ![Export](docs/screenshots/export.png) |
| *Inspect flagged files & approve rules* | *Disk-space check, copy & silent EXIF writes* |

![Reports](docs/screenshots/reports.png)
*5. Verify results, inspect any per-file errors, save a JSON report, or open the output folder in Explorer.*

---

## Quick Start

### End Users (Windows 10 / 11 x64)
1. Extract your Google Takeout `.zip` archives into a single folder (e.g., `D:\Takeout`).
2. Run the **Takeout Studio** installer (`Takeout Studio_0.1.0_x64-setup.exe` or `.msi`).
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

- **Stack:** Tauri v2, React, TypeScript, Tailwind CSS v4, Rust (`jwalk`, `blake3`, `rayon`, `sysinfo`), ExifTool.
- **Images:** `.jpg`, `.jpeg`, `.png`, `.heic`, `.heif`, `.webp`, `.gif`, `.bmp`, `.tif`, `.tiff`, `.dng`, `.raw`
- **Videos:** `.mp4`, `.mov`, `.m4v`, `.mkv`, `.avi`, `.webm`, `.3gp`, `.mts`, `.wmv`
- **Current Limitations (`v0.1.0`):**
  - Windows x64 only; requires extracted folders (direct `.zip` import is planned).
  - Unmatched and ambiguous fallback rules (`parse_filename`, `use_folder_year`, `use_first_match`) currently copy files as-is to avoid writing inaccurate dates.

</details>

---

## License & Acknowledgements

### License

- **Takeout Studio source code:** Licensed under the [MIT License](LICENSE).
- **Bundled ExifTool binary:** Release builds bundle [ExifTool](https://exiftool.org/) by Phil Harvey, which is dual-licensed under the GNU GPL (v1 or later) and the Artistic License (same terms as Perl). See `src-tauri/resources/THIRD-PARTY-LICENSES.txt` for details.

### Author & Acknowledgements

- Created by **Anshuman Tripathy** ([@nuweshhh](https://github.com/nuweshhh))
- Powered by [Tauri](https://v2.tauri.app/), [ExifTool](https://exiftool.org/) by Phil Harvey, [jwalk](https://crates.io/crates/jwalk), [BLAKE3](https://crates.io/crates/blake3), [Rayon](https://crates.io/crates/rayon), [sysinfo](https://crates.io/crates/sysinfo), [Tailwind CSS](https://tailwindcss.com/), and [Lucide](https://lucide.dev/).