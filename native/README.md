# Takeout Studio: Slint port

A native Windows interface for [Takeout Studio](../README.md), written in Rust with [Slint](https://slint.dev). It replaces the Tauri + React front end and compiles the same export engine directly from [`src-tauri/src`](../src-tauri/src).

Port by Loki Δ∇∆ ([LokiAnomaly](https://github.com/LokiAnomaly/takeout-studio)). Original app and engine by [nuweshhh](https://github.com/nuweshhh/takeout-studio).

## Screenshots

| Import | Review |
| :---: | :---: |
| ![Import page with scan results](screenshots/import.webp) | ![Review page](screenshots/review.webp) |

| Export | Report |
| :---: | :---: |
| ![Export page](screenshots/export.webp) | ![Report page after an export](screenshots/report.webp) |

<p align="center"><img src="screenshots/about.webp" alt="About page" width="50%"></p>

## What it is

- A single `.exe` with ExifTool embedded. It needs no WebView2 and no Visual C++ redistributable.
- Drawn by Slint's Skia OpenGL renderer in the Fluent style, with the Mica backdrop where Windows supports it.
- The same engine as the original app, with sources kept read-only.

On first launch, ExifTool is unpacked to `%LOCALAPPDATA%\TakeoutStudioNative\<version>`.

## Download

Open the repository's **Actions** tab, pick a successful **Native (Slint) build** run and download the `takeout-studio-native-windows` artifact. GitHub requires you to be signed in to download artifacts.

## Using it

1. **Import:** choose one extracted Takeout folder, or one or more `.zip` / `.tgz` / `.tar.gz` archives. The scan starts immediately. A new choice replaces the previous one.
2. **Review:** set the timezone conversion and the rules below.
3. **Export:** choose a destination, folder structure and album handling, then **Start export**.
4. **Report:** see the counts and any errors, and open the output folder.

### Settings

| Setting | Page | Choices (default first) |
| :--- | :--- | :--- |
| Timezone conversion | Review | GPS → Local fallback, System local, Raw UTC |
| Missing dates | Review | Read from filename, Use folder year, Skip |
| Duplicates | Review | Keep first, Keep all |
| Ambiguous matches | Review | Skip, Use first match |
| Skip trash, Write favorites, Write people tags, Fix wrong extensions, Skip corrupted files | Review | All on by default |
| Folder structure | Export | Preserve Takeout folders, YYYY/MM, Flat |
| Album handling | Export | Keep separate, Hardlink, Merge into timeline, Skip albums |

With **Preserve Takeout folders**, *Merge into timeline* gives the same layout as *Keep separate*.

### Resuming

If the destination holds a checkpoint from an export with the same settings, **Resume the previous export** appears. If the settings differ, the app says so and does not offer to resume.

## Differences from the original app

The port does not currently have:

- macOS or Linux builds
- the update checker
- drag and drop, keyboard shortcuts or themes
- mixing folders and archives, or adding several folders, in one run
- lists of the files flagged during the scan
- a suspicious date rule (such dates are kept as they are)
- speed and time remaining during export
- retrying failed files, or saving a JSON report
- remembering your settings between launches

## Building from source

You need Windows x64, Rust stable (1.85 or later, via `rustup`), and Visual Studio with the C++ workload and its Clang tools. Skia is compiled from source for the static C runtime, so the first build takes a long time.

In PowerShell, from the repository root:

```powershell
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -property installationPath
$llvm = "$vs\VC\Tools\Llvm\x64"
$env:LLVM_HOME = $llvm
$env:LIBCLANG_PATH = "$llvm\bin"
$env:CLANG_PATH = "$llvm\bin\clang.exe"
$env:RUSTFLAGS = "-C target-feature=+crt-static"
git config --global core.longpaths true

cd native
cargo build --release --locked
```

The result is `native\target\release\takeout-studio-native.exe`. You also need Python 3 and Git on `PATH` for the Skia build. CI uses the same settings, in [`native.yml`](../.github/workflows/native.yml).

### Troubleshooting

| Error | Cause |
| :--- | :--- |
| `undeclared identifier '__builtin_ia32_sqrtss'` | An older LLVM on `PATH` is supplying the headers. Set `CLANG_PATH` as above. |
| `STL1000` | The Clang in use is too old for your Visual Studio headers. Use the one bundled with Visual Studio. |
| A 404 while downloading Skia binaries | Expected: there are none for this configuration, so it builds from source. |

## Layout

| Path | Contents |
| :--- | :--- |
| `ui/app.slint` | The whole interface |
| `ui/icons/` | Sidebar icons |
| `src/main.rs` | Connects the interface to the engine |
| `tauri-stub/` | Stand-in `tauri` crate, so the engine compiles without Tauri |
| `screenshots/` | Images used in this file |

## License

The port is licensed under [GPL-3.0-or-later](LICENSE). The engine in `src-tauri/` is [MIT](../LICENSE). Bundled ExifTool is by Phil Harvey; see the [third-party licenses](../src-tauri/resources/THIRD-PARTY-LICENSES.txt).

**#MadeWithSlint**
