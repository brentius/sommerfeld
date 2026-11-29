// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The Sommerfeld desktop app: the Tauri shell around the Rust core.
//!
//! Launch behaviour follows spec section 9.5, modelled on T3 Code's desktop
//! shell (`apps/desktop/src/window/DesktopWindow.ts`):
//! - the window is created hidden, with a background matching the OS theme
//!   (pure black or white), so there is no white flash;
//! - the frontend calls [`app_ready`] after its first real frame, and only
//!   then is the window shown;
//! - window position and size are restored (`tauri-plugin-window-state`);
//! - a second launch hands its file to the running app (`tauri-plugin-single-instance`);
//! - the last design reopens.

pub mod channel;
pub mod cli_shim;
pub mod fatal;
pub mod project;
pub mod results;
pub mod updates;
pub mod view;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use notify::{RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, window::Color};
use tauri_specta::{Event, collect_commands, collect_events};

use channel::Channel;
use project::Project;
use results::{ResultsChanged, SolveMode, Solver};
use updates::{UpdateChanged, Updates, machine::UpdateState};
use view::*;

/// The open design changed outside a command (on disk, or a file handed over by a second launch).
#[derive(Clone, Debug, Serialize, Deserialize, Type, Event)]
pub struct ProjectChanged(pub ProjectView);

/// A second launch asked to open a file while the design has unsaved changes;
/// the frontend asks before replacing it.
#[derive(Clone, Debug, Serialize, Deserialize, Type, Event)]
pub struct OpenRequested(pub String);

struct AppState {
    project: Mutex<Project>,
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
    started: Instant,
    /// The engine's version line, found in the background after startup
    /// (`None` until it has been looked for).
    engine: Mutex<Option<Option<String>>>,
    shown: Mutex<bool>,
    /// The page has reported its first frame.
    reported: std::sync::atomic::AtomicBool,
    /// Startup milestones (name, ms since process start), for the startup probe.
    milestones: Mutex<Vec<(&'static str, f64)>>,
}

fn milestone(app: &AppHandle, name: &'static str) {
    let st = app.state::<AppState>();
    let ms = st.started.elapsed().as_secs_f64() * 1e3;
    st.milestones.lock().expect("lock").push((name, ms));
}

type Res<T> = Result<T, String>;

fn view(state: &AppState) -> ProjectView {
    let engine = state.engine.lock().expect("lock").clone();
    let mut v = state
        .project
        .lock()
        .expect("lock")
        .view(engine.clone().flatten());
    v.engine_checked = engine.is_some();
    v
}

fn last_project_file(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("last-project.txt"))
}

fn remember(app: &AppHandle, path: &Path) {
    if let Some(f) = last_project_file(app) {
        let _ = std::fs::create_dir_all(f.parent().expect("parent"));
        let _ = std::fs::write(f, path.display().to_string());
    }
}

/// Watch the project file and apply changes made outside the app.
fn watch(app: &AppHandle, path: &Path) {
    let state = app.state::<AppState>();
    let file = path.to_path_buf();
    let handle = app.clone();
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(ev) = res else { return };
        if !ev.paths.iter().any(|p| p.file_name() == file.file_name()) {
            return;
        }
        let Ok(text) = std::fs::read_to_string(&file) else {
            return;
        };
        let st = handle.state::<AppState>();
        let changed = {
            let mut p = st.project.lock().expect("lock");
            let before = (p.history.text().to_string(), p.pending_external.is_some());
            p.on_disk_change(text);
            before != (p.history.text().to_string(), p.pending_external.is_some())
        };
        if changed {
            let _ = ProjectChanged(view(&st)).emit(&handle);
        }
    });
    let Ok(mut w) = watcher else { return };
    if let Some(dir) = path.parent()
        && w.watch(dir, RecursiveMode::NonRecursive).is_ok()
    {
        *state.watcher.lock().expect("lock") = Some(w);
    }
}

/// With `SOMMERFELD_TRACE` set, append timing notes to `<temp>/sommerfeld-trace.log`.
fn trace(app: &AppHandle, what: &str) {
    if std::env::var_os("SOMMERFELD_TRACE").is_none() {
        return;
    }
    use std::io::Write;
    let ms = app.state::<AppState>().started.elapsed().as_secs_f64() * 1e3;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::temp_dir().join("sommerfeld-trace.log"))
    {
        let _ = writeln!(f, "{ms:10.1} ms  {what}");
    }
}

fn open_path(app: &AppHandle, path: &Path) -> Res<ProjectView> {
    trace(app, "open: start");
    let p = Project::open(path)?;
    trace(app, "open: read");
    let state = app.state::<AppState>();
    *state.project.lock().expect("lock") = p;
    trace(app, "open: locked and replaced");
    watch(app, path);
    trace(app, "open: watching");
    remember(app, path);
    let v = view(&state);
    trace(app, "open: view computed");
    Ok(v)
}

// ------------------------------------------------------------------ commands

/// The open design.
#[tauri::command]
#[specta::specta]
fn get_project(state: tauri::State<'_, AppState>) -> ProjectView {
    view(&state)
}

/// Start a new, unsaved design.
#[tauri::command]
#[specta::specta]
fn new_project(state: tauri::State<'_, AppState>) -> ProjectView {
    *state.project.lock().expect("lock") = Project::untitled();
    *state.watcher.lock().expect("lock") = None;
    view(&state)
}

/// Open a design file.
#[tauri::command]
#[specta::specta]
fn open_project(app: AppHandle, path: String) -> Res<ProjectView> {
    open_path(&app, Path::new(&path))
}

/// Apply an edit. Edits with the same `group` (one slider drag) undo together.
#[tauri::command]
#[specta::specta]
fn edit(
    state: tauri::State<'_, AppState>,
    edit: EditRequest,
    group: Option<String>,
) -> Res<ProjectView> {
    state
        .project
        .lock()
        .expect("lock")
        .edit(edit, group.as_deref())?;
    Ok(view(&state))
}

/// End the current edit group (for example when a drag ends).
#[tauri::command]
#[specta::specta]
fn end_edit_group(state: tauri::State<'_, AppState>) {
    state.project.lock().expect("lock").history.end_group();
}

/// Undo the last change.
#[tauri::command]
#[specta::specta]
fn undo(state: tauri::State<'_, AppState>) -> ProjectView {
    state.project.lock().expect("lock").history.undo();
    view(&state)
}

/// Redo the last undone change.
#[tauri::command]
#[specta::specta]
fn redo(state: tauri::State<'_, AppState>) -> ProjectView {
    state.project.lock().expect("lock").history.redo();
    view(&state)
}

/// Save, to `path` if given (Save As).
#[tauri::command]
#[specta::specta]
fn save(app: AppHandle, path: Option<String>) -> Res<ProjectView> {
    let state = app.state::<AppState>();
    let target = path.map(PathBuf::from);
    let saved_to = {
        let mut p = state.project.lock().expect("lock");
        p.save(target.as_deref())?;
        p.path.clone()
    };
    if let (Some(path), true) = (saved_to, target.is_some()) {
        watch(&app, &path);
        remember(&app, &path);
    }
    Ok(view(&state))
}

/// Answer the "changed on disk" prompt.
#[tauri::command]
#[specta::specta]
fn resolve_external_change(
    state: tauri::State<'_, AppState>,
    choice: ExternalChoice,
) -> ProjectView {
    state.project.lock().expect("lock").resolve_external(choice);
    view(&state)
}

/// Drag a wire end or a named point in the 3D view to `to` (metres).
/// `snap` connects to a named point; `param` answers a request to choose
/// which parameter changes.
#[tauri::command]
#[specta::specta]
fn drag(
    state: tauri::State<'_, AppState>,
    handle: DragHandle,
    to: [f64; 3],
    snap: Option<String>,
    param: Option<String>,
) -> Res<DragResult> {
    let (choose, miss) =
        state
            .project
            .lock()
            .expect("lock")
            .drag(&handle, to, snap.as_deref(), param.as_deref())?;
    Ok(DragResult {
        view: choose.is_empty().then(|| view(&state)),
        choose,
        miss,
    })
}

fn channel_of(app: &AppHandle) -> Channel {
    Channel::from_identifier(&app.config().identifier)
}

fn cli_paths(app: &AppHandle) -> Option<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let cli = exe
        .parent()?
        .join(format!("sommerfeld-cli{}", std::env::consts::EXE_SUFFIX));
    let data = app.path().app_data_dir().ok()?;
    cli.is_file().then_some((data, cli))
}

/// Whether the `sommerfeld` command is set up.
#[tauri::command]
#[specta::specta]
fn cli_status(app: AppHandle) -> CliStatus {
    match cli_paths(&app) {
        Some((data, _)) => {
            let launcher = cli_shim::launcher_path(&data, channel_of(&app).command());
            let dir = launcher.parent().expect("parent").to_path_buf();
            CliStatus {
                launcher: Some(launcher.display().to_string()),
                on_path: cli_shim::on_path(&dir),
                plan: if cfg!(windows) {
                    format!(
                        "Add {} to your user PATH (HKCU\\Environment). No admin rights are needed.",
                        dir.display()
                    )
                } else {
                    format!(
                        "Add this line to ~/.profile:\n{}",
                        cli_shim::profile_line(&dir)
                    )
                },
            }
        }
        None => CliStatus {
            launcher: None,
            on_path: false,
            plan: "The command-line tool is only bundled with installed builds.".into(),
        },
    }
}

/// Add the launcher's folder to the user's PATH.
#[tauri::command]
#[specta::specta]
fn cli_add_to_path(app: AppHandle) -> Res<String> {
    let (data, _) =
        cli_paths(&app).ok_or("the command-line tool is only bundled with installed builds")?;
    let dir = cli_shim::launcher_path(&data, channel_of(&app).command())
        .parent()
        .expect("parent")
        .to_path_buf();
    cli_shim::add_to_path(&dir)
}

/// Solve the design as it is now, in the background: `live` for one quick
/// frequency while dragging, `full` for the sweep, pattern and trust checks.
/// Results arrive as `ResultsChanged` events; returns the run number.
#[tauri::command]
#[specta::specta]
fn solve(app: AppHandle, mode: SolveMode, analysis: Option<String>) -> u32 {
    let (text, path) = {
        let st = app.state::<AppState>();
        let p = st.project.lock().expect("lock");
        (p.history.text().to_string(), p.path.clone())
    };
    app.state::<Solver>()
        .start(&app, text, path, mode, analysis)
}

/// Stop the running solve.
#[tauri::command]
#[specta::specta]
fn cancel_solve(solver: tauri::State<'_, Solver>) {
    solver.cancel();
}

/// The updater's state.
#[tauri::command]
#[specta::specta]
fn update_state(updates: tauri::State<'_, Updates>) -> UpdateState {
    updates.state()
}

/// Ask the update feed now (and download a newer version in the background).
#[tauri::command]
#[specta::specta]
async fn update_check(app: AppHandle) -> UpdateState {
    let u = app.state::<Updates>();
    u.check(&app, true).await
}

/// Download the available update (for "Retry").
#[tauri::command]
#[specta::specta]
async fn update_download(app: AppHandle) -> UpdateState {
    let u = app.state::<Updates>();
    u.download(&app).await
}

/// Install the downloaded update and restart. The window has already asked
/// about unsaved changes.
#[tauri::command]
#[specta::specta]
async fn update_install(app: AppHandle) -> UpdateState {
    let u = app.state::<Updates>();
    u.install(&app, true).await
}

/// This build's channel and version, for the about line.
#[tauri::command]
#[specta::specta]
fn app_info(app: AppHandle) -> AppInfo {
    AppInfo {
        name: app.package_info().name.clone(),
        version: app.package_info().version.to_string(),
        channel: Channel::from_identifier(&app.config().identifier),
        command: Channel::from_identifier(&app.config().identifier)
            .command()
            .to_string(),
    }
}

/// Called by the frontend after its first real frame: show the window.
#[tauri::command]
#[specta::specta]
fn app_ready(app: AppHandle) -> StartupReport {
    let state = app.state::<AppState>();
    let ms = state.started.elapsed().as_secs_f64() * 1e3;
    let mut shown = state.shown.lock().expect("lock");
    let first = !*shown;
    if first {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.show();
            let _ = w.set_focus();
        }
        *shown = true;
        fatal::mark_started();
    }
    // The first report from the page (even if the safety fallback showed
    // the window first, which the probe then records as a failure).
    if !state
        .reported
        .swap(true, std::sync::atomic::Ordering::SeqCst)
        && std::env::var_os("SOMMERFELD_STARTUP_PROBE").is_some()
    {
        // For the startup benchmark: report and quit.
        let mut parts: Vec<String> = state
            .milestones
            .lock()
            .expect("lock")
            .iter()
            .map(|(k, v)| format!("\"{k}\": {v:.1}"))
            .collect();
        parts.push(format!("\"window_shown_ms\": {ms:.1}"));
        parts.push(format!("\"fallback\": {}", u8::from(!first)));
        println!("{{{}}}", parts.join(", "));
        app.exit(0);
    }
    StartupReport {
        window_shown_ms: ms,
    }
}

/// The command and event contract, shared with the TypeScript bindings.
pub fn specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            get_project,
            new_project,
            open_project,
            edit,
            end_edit_group,
            undo,
            redo,
            save,
            resolve_external_change,
            drag,
            solve,
            cancel_solve,
            update_state,
            update_check,
            update_download,
            update_install,
            app_info,
            cli_status,
            cli_add_to_path,
            app_ready,
        ])
        .events(collect_events![
            ProjectChanged,
            OpenRequested,
            UpdateChanged,
            ResultsChanged
        ])
}

/// Write the TypeScript bindings to `path`.
pub fn export_bindings(path: &Path) -> Result<(), String> {
    specta_builder()
        .export(
            specta_typescript::Typescript::default()
                .header("// SPDX-License-Identifier: GPL-3.0-or-later\n// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors\n// Generated from app/src-tauri by tauri-specta. Do not edit.\n// @ts-nocheck"),
            path,
        )
        .map_err(|e| e.to_string())
}

/// A design file named on the command line, resolved against `cwd`.
pub fn sfd_arg(args: &[String], cwd: &Path) -> Option<PathBuf> {
    args.iter()
        .skip(1)
        .find(|a| a.to_ascii_lowercase().ends_with(".sfd"))
        .map(|a| {
            let p = PathBuf::from(a);
            if p.is_absolute() { p } else { cwd.join(p) }
        })
}

/// Run the app.
pub fn run() {
    fatal::install_panic_hook();
    let started = Instant::now();
    let builder = specta_builder();

    let result = tauri::Builder::default()
        // Must be first, so a second launch exits before doing any work.
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            trace(app, "second launch: callback");
            if let Some(path) = sfd_arg(&argv, Path::new(&cwd)) {
                let dirty = app
                    .state::<AppState>()
                    .project
                    .lock()
                    .expect("lock")
                    .history
                    .dirty();
                if dirty {
                    // Never drop unsaved work: the frontend asks first.
                    let _ = OpenRequested(path.display().to_string()).emit(app);
                } else if let Ok(v) = open_path(app, &path) {
                    let _ = ProjectChanged(v).emit(app);
                }
            }
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
            trace(app, "second launch: done");
        }))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                // The app shows the window itself, after the first frame.
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::all()
                        - tauri_plugin_window_state::StateFlags::VISIBLE,
                )
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(AppState {
            project: Mutex::new(Project::untitled()),
            watcher: Mutex::new(None),
            started,
            engine: Mutex::new(None),
            shown: Mutex::new(false),
            reported: std::sync::atomic::AtomicBool::new(false),
            milestones: Mutex::new(Vec::new()),
        })
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            // For checking the failure dialog by hand.
            if std::env::var_os("SOMMERFELD_TEST_STARTUP_FAILURE").is_some() {
                return Err(
                    "a simulated startup failure (SOMMERFELD_TEST_STARTUP_FAILURE is set)".into(),
                );
            }
            builder.mount_events(app);
            let handle = app.handle().clone();
            app.manage(Updates::new(&handle));
            app.manage(Solver::default());
            Updates::start(&handle);
            milestone(&handle, "setup_ms");

            // The design to open: one named on the command line, else the last one.
            let args: Vec<String> = std::env::args().collect();
            let cwd = std::env::current_dir().unwrap_or_default();
            let target = sfd_arg(&args, &cwd).or_else(|| {
                let f = last_project_file(&handle)?;
                let p = PathBuf::from(std::fs::read_to_string(f).ok()?.trim());
                p.is_file().then_some(p)
            });
            if let Some(p) = target {
                let _ = open_path(&handle, &p);
            }

            // Hidden until the first frame, on a background matching the OS theme.
            let dark = matches!(dark_light::detect(), Ok(dark_light::Mode::Dark));
            let bg = if dark {
                Color(0, 0, 0, 255)
            } else {
                Color(255, 255, 255, 255)
            };
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Sommerfeld")
                .inner_size(1280.0, 800.0)
                .min_inner_size(760.0, 480.0)
                .visible(false)
                .background_color(bg)
                .background_throttling(tauri::utils::config::BackgroundThrottlingPolicy::Disabled)
                .build()?;
            let _ = window.set_background_color(Some(bg));
            milestone(&handle, "window_built_ms");

            // Find the engine off the startup path: starting nec2c costs a
            // process launch, which endpoint protection can make slow.
            let h = handle.clone();
            std::thread::spawn(move || {
                let found = sommerfeld_nec2::locate_nec2c().ok().and_then(|bin| {
                    let out = std::process::Command::new(bin).arg("-v").output().ok()?;
                    Some(
                        String::from_utf8_lossy(&out.stdout)
                            .lines()
                            .next()?
                            .trim()
                            .to_string(),
                    )
                });
                let st = h.state::<AppState>();
                *st.engine.lock().expect("lock") = Some(found);
                let _ = ProjectChanged(view(&st)).emit(&h);
            });

            // The terminal command, for installed builds.
            if let Some((data, cli)) = cli_paths(&handle) {
                let _ = cli_shim::install(&data, channel_of(&handle).command(), &cli);
            }

            // If the frontend never reports (a crashed UI), show the window anyway.
            let h = handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(5));
                let st = h.state::<AppState>();
                let mut shown = st.shown.lock().expect("lock");
                if !*shown {
                    if let Some(w) = h.get_webview_window("main") {
                        let _ = w.show();
                        fatal::mark_started();
                    }
                    *shown = true;
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!());
    match result {
        Ok(app) => app.run(|app, event| {
            // Quitting with an update downloaded installs it (spec 9.6).
            if let tauri::RunEvent::Exit = event
                && let Some(u) = app.try_state::<Updates>()
            {
                u.install_on_exit(app);
            }
        }),
        Err(e) => {
            fatal::report(&e.to_string());
            std::process::exit(1);
        }
    }
}
