// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Startup never fails silently (spec section 9.5, item 11).
//!
//! If the app can't start (no webview runtime, a broken install, a panic
//! during setup), a native dialog says so in plain words and offers to copy
//! the diagnostics. The same text is written to a file in the temporary
//! folder, so it survives even if the dialog can't be shown.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static REPORTED: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);

/// The window is up: later panics are not startup failures (the threads
/// that can panic handle their own errors), so the hook stays quiet.
pub fn mark_started() {
    STARTED.store(true, Ordering::SeqCst);
}

/// The diagnostics for a fatal error: what happened and on what system.
pub fn diagnostics(message: &str) -> String {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    format!(
        "Sommerfeld {version} could not start.\n\n\
         Error: {message}\n\n\
         OS: {os} ({arch})\n\
         Executable: {exe}\n\
         Arguments: {args:?}\n",
        version = env!("CARGO_PKG_VERSION"),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        args = std::env::args().skip(1).collect::<Vec<_>>(),
    )
}

/// Write the diagnostics to a file and return its path.
fn write_report(text: &str) -> Option<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let path = std::env::temp_dir().join(format!("sommerfeld-startup-error-{stamp}.txt"));
    std::fs::write(&path, text).ok()?;
    Some(path)
}

/// Put `text` on the clipboard with the system's own tool.
fn copy_to_clipboard(text: &str) -> bool {
    let tools: &[(&str, &[&str])] = if cfg!(windows) {
        &[("clip.exe", &[])]
    } else if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    };
    for (tool, args) in tools {
        let Ok(mut child) = std::process::Command::new(tool)
            .args(*args)
            .stdin(std::process::Stdio::piped())
            .spawn()
        else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        if child.wait().is_ok_and(|s| s.success()) {
            return true;
        }
    }
    false
}

/// Report a fatal error once: a file, the console, and a dialog with a copy button.
pub fn report(message: &str) {
    if REPORTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let text = diagnostics(message);
    eprintln!("{text}");
    let file = write_report(&text);
    let saved = file
        .as_ref()
        .map(|p| format!("\n\nThe details were saved to {}.", p.display()))
        .unwrap_or_default();
    // Tests and scripted runs never block on a dialog.
    if std::env::var_os("SOMMERFELD_NO_DIALOGS").is_some() {
        return;
    }
    let first_line = message.lines().next().unwrap_or(message);
    let answer = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Sommerfeld couldn't start")
        .set_description(format!(
            "Something went wrong while starting Sommerfeld:\n\n{first_line}{saved}\n\nIf this keeps happening, please report it with the diagnostics."
        ))
        .set_buttons(rfd::MessageButtons::OkCancelCustom(
            "Copy diagnostics".into(),
            "Close".into(),
        ))
        .show();
    if answer == rfd::MessageDialogResult::Custom("Copy diagnostics".into()) {
        copy_to_clipboard(&text);
    }
}

/// Report panics the same way (then the default hook prints them as usual).
pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = match info.payload().downcast_ref::<&str>() {
            Some(s) => (*s).to_string(),
            None => info
                .payload()
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_else(|| "a panic".into()),
        };
        if STARTED.load(Ordering::SeqCst) {
            default(info);
            return;
        }
        let at = info
            .location()
            .map(|l| format!(" (at {}:{})", l.file(), l.line()))
            .unwrap_or_default();
        report(&format!("{message}{at}"));
        default(info);
    }));
}
