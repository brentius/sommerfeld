// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The `sommerfeld` terminal command (spec section 9.5, item 9), modelled on
//! T3 Code's `apps/desktop/src/app/DesktopCliShim.ts`.
//!
//! The app writes a small launcher script into its own per-user folder
//! (`<app data>/bin/`, so no admin rights are needed) that runs the CLI
//! bundled next to the app. It is rewritten atomically whenever the app
//! starts from a different place, it is never written over a `sommerfeld`
//! script the app didn't write (recognised by [`MARKER`]), and if the app has
//! moved the script says so instead of failing obscurely. Adding the folder
//! to PATH is offered, never done silently.

use std::path::{Path, PathBuf};

/// The line that marks a launcher this app wrote.
pub const MARKER: &str = "Written by Sommerfeld: runs the CLI bundled with the desktop app.";

const MOVED: &str =
    "Sommerfeld has moved or been removed. Open the app once to update this command.";

fn shell_word(s: &str) -> String {
    format!("'{}'", s.replace('\'', r#"'"'"'"#))
}

/// The launcher script text for the CLI at `cli`.
pub fn render(cli: &Path, windows: bool) -> String {
    let cli = cli.display().to_string();
    if windows {
        // cmd.exe expands % even inside quotes; Windows paths can't contain ".
        let c = cli.replace('%', "%%");
        [
            "@echo off".to_string(),
            format!("rem {MARKER}"),
            "setlocal EnableExtensions DisableDelayedExpansion".to_string(),
            // A goto, not a parenthesized block: "Program Files (x86)" would close it early.
            format!("if exist \"{c}\" goto run"),
            format!("echo {MOVED} 1>&2"),
            "exit /b 127".to_string(),
            ":run".to_string(),
            format!("\"{c}\" %*"),
            "exit /b %ERRORLEVEL%".to_string(),
            String::new(),
        ]
        .join("\r\n")
    } else {
        [
            "#!/bin/sh".to_string(),
            format!("# {MARKER}"),
            format!("cli={}", shell_word(&cli)),
            "if [ ! -x \"$cli\" ]; then".to_string(),
            format!("  echo \"{MOVED}\" >&2"),
            "  exit 127".to_string(),
            "fi".to_string(),
            "exec \"$cli\" \"$@\"".to_string(),
            String::new(),
        ]
        .join("\n")
    }
}

/// Where the launcher goes: `<app data>/bin/sommerfeld[.cmd]`.
pub fn launcher_path(app_data: &Path, command: &str) -> PathBuf {
    app_data.join("bin").join(if cfg!(windows) {
        format!("{command}.cmd")
    } else {
        command.to_string()
    })
}

/// Write or refresh the launcher for the CLI at `cli`. Returns the launcher
/// path, or `None` if a script the app didn't write is in the way.
pub fn install(app_data: &Path, command: &str, cli: &Path) -> std::io::Result<Option<PathBuf>> {
    let path = launcher_path(app_data, command);
    let content = render(cli, cfg!(windows));
    if let Ok(existing) = std::fs::read_to_string(&path) {
        if !existing.contains(MARKER) {
            return Ok(None);
        }
        if existing == content {
            return Ok(Some(path));
        }
    }
    std::fs::create_dir_all(path.parent().expect("has a parent"))?;
    // Unique per process: two starts at once must not interleave.
    let staging = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&staging, &content)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&staging, &path)?;
    Ok(Some(path))
}

/// Whether `dir` is on the PATH this process sees.
pub fn on_path(dir: &Path) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d == dir))
}

/// The shell-profile line that would add `dir` to PATH (macOS, Linux).
pub fn profile_line(dir: &Path) -> String {
    format!(
        "export PATH={}:\"$PATH\"  # added by Sommerfeld",
        shell_word(&dir.display().to_string())
    )
}

/// Add `dir` to the user's PATH: the per-user `Path` in the registry on
/// Windows (no admin rights), or a line in `~/.profile` elsewhere. Returns
/// what was changed.
pub fn add_to_path(dir: &Path) -> Result<String, String> {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
        let env = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags("Environment", KEY_READ | KEY_WRITE)
            .map_err(|e| format!("can't open HKCU\\Environment: {e}"))?;
        let current: String = env.get_value("Path").unwrap_or_default();
        let d = dir.display().to_string();
        if current.split(';').any(|p| p.eq_ignore_ascii_case(&d)) {
            return Ok(format!("{d} is already on your PATH"));
        }
        let new = if current.is_empty() {
            d.clone()
        } else {
            format!("{current};{d}")
        };
        // REG_EXPAND_SZ, as Windows itself writes it.
        let value = winreg::RegValue {
            vtype: winreg::enums::RegType::REG_EXPAND_SZ,
            bytes: new
                .encode_utf16()
                .chain([0])
                .flat_map(|u| u.to_le_bytes())
                .collect(),
        };
        env.set_raw_value("Path", &value)
            .map_err(|e| format!("can't update your PATH: {e}"))?;
        Ok(format!(
            "added {d} to your user PATH (new terminals will see it)"
        ))
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
        let profile = Path::new(&home).join(".profile");
        let line = profile_line(dir);
        let existing = std::fs::read_to_string(&profile).unwrap_or_default();
        if existing.contains(&line) {
            return Ok(format!("{} already adds it", profile.display()));
        }
        let mut text = existing;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&line);
        text.push('\n');
        std::fs::write(&profile, text)
            .map_err(|e| format!("can't write {}: {e}", profile.display()))?;
        Ok(format!("added `{line}` to {}", profile.display()))
    }
}
