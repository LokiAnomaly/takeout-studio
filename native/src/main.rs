#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(dead_code)]
// The engine is compiled straight from the Tauri crate, unchanged.
#[path = "../../src-tauri/src/archive.rs"] mod archive;
#[path = "../../src-tauri/src/dates.rs"] mod dates;
#[path = "../../src-tauri/src/dedup.rs"] mod dedup;
#[path = "../../src-tauri/src/matcher.rs"] mod matcher;
#[path = "../../src-tauri/src/models.rs"] mod models;
#[path = "../../src-tauri/src/scanner.rs"] mod scanner;
#[path = "../../src-tauri/src/timezone.rs"] mod timezone;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let app = App::new()?;
    let weak = app.as_weak();
    app.on_pick_folder(move || {
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            scan(weak.clone(), vec![dir.display().to_string()]);
        }
    });
    let weak = app.as_weak();
    app.on_pick_archives(move || {
        let dialog = rfd::FileDialog::new().add_filter("Takeout archives", &["zip", "tgz", "gz"]);
        if let Some(files) = dialog.pick_files() {
            scan(weak.clone(), files.iter().map(|f| f.display().to_string()).collect());
        }
    });
    app.show()?;
    // The native window only exists once the event loop is running.
    #[cfg(windows)]
    let timer = slint::Timer::default();
    #[cfg(windows)]
    {
        let weak = app.as_weak();
        timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(50), move || {
            if let Some(app) = weak.upgrade() {
                let handle = app.window().window_handle();
                app.set_mica(window_vibrancy::apply_mica(&handle, None).is_ok());
            }
        });
    }
    slint::run_event_loop()
}

fn scan(weak: slint::Weak<App>, paths: Vec<String>) {
    let Some(app) = weak.upgrade() else { return };
    app.set_busy(true);
    app.set_status("Scanning…".into());
    app.set_has_result(false);
    std::thread::spawn(move || {
        let result = scanner::scan_sources(&paths);
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.set_busy(false);
            match result {
                Ok(s) => {
                    app.set_status(s.source_path.as_str().into());
                    let rows: Vec<Stat> = [
                        ("Photos", s.photos_found),
                        ("Videos", s.videos_found),
                        ("JSON sidecars", s.json_sidecars),
                        ("Ready to process", s.ready_to_process),
                        ("Missing dates", s.missing_dates),
                        ("Possible duplicates", s.possible_duplicates),
                    ]
                    .into_iter()
                    .map(|(label, n)| Stat { label: label.into(), value: n.to_string().into() })
                    .collect();
                    app.set_stats(slint::ModelRc::new(slint::VecModel::from(rows)));
                    app.set_has_result(true);
                }
                Err(e) => app.set_status(format!("Scan failed: {e}").into()),
            }
        });
    });
}
