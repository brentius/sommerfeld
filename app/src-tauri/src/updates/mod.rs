// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! In-app updates (spec section 9.6), modelled on T3 Code's
//! `apps/desktop/src/updates/`.
//!
//! - The app follows its own channel's feed: `update-feed/<channel>.json` on
//!   GitHub Releases, written by the release workflow and signed with the
//!   Tauri updater key. A check is an anonymous request with no telemetry.
//! - It checks shortly after startup and then every few hours, downloads in
//!   the background, and shows a quiet "Update ready" pill.
//! - It installs when you quit or click "Restart to update", never over
//!   unsaved changes (the window asks first), checks once more just before
//!   installing so a newer release wins, saves the window state, and hides
//!   the window while the installer runs.
//! - Stable and nightly are separate apps (`crate::channel`), so an update
//!   never moves an install to another channel or to an older version.

pub mod machine;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};
use tauri_specta::Event;

use crate::channel::Channel;
use machine::{UpdateState, is_newer, parse_notes, select_notes};

/// Where the feeds live. `SOMMERFELD_UPDATE_FEED` overrides it (a local
/// server, for testing the whole flow).
const FEED_BASE: &str = "https://github.com/brentius/sommerfeld/releases/download/update-feed";
/// The first check after startup, and the interval after that.
const FIRST_CHECK: Duration = Duration::from_secs(20);
const CHECK_EVERY: Duration = Duration::from_secs(4 * 60 * 60);
/// Release notes shown in full before "...and N more".
const MAX_NOTES: usize = 5;

/// The update state changed.
#[derive(Clone, Debug, Serialize, Deserialize, Type, Event)]
pub struct UpdateChanged(pub UpdateState);

/// The updater.
pub struct Updates {
    state: Mutex<UpdateState>,
    update: Mutex<Option<Update>>,
    /// The downloaded, signature-checked installer and its version.
    bytes: Mutex<Option<(String, Vec<u8>)>>,
    busy: AtomicBool,
    installing: AtomicBool,
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

fn feed_url(channel: Channel) -> Result<tauri::Url, String> {
    let base = std::env::var("SOMMERFELD_UPDATE_FEED").unwrap_or_else(|_| FEED_BASE.into());
    format!("{}/{}.json", base.trim_end_matches('/'), channel.as_str())
        .parse()
        .map_err(|e| format!("bad update feed address: {e}"))
}

impl Updates {
    /// The updater for this build.
    pub fn new(app: &AppHandle) -> Self {
        let channel = Channel::from_identifier(&app.config().identifier);
        let version = app.package_info().version.to_string();
        let disabled = if std::env::var_os("SOMMERFELD_DISABLE_UPDATES").is_some() {
            Some("Updates are turned off (SOMMERFELD_DISABLE_UPDATES is set).".to_string())
        } else if std::env::var_os("SOMMERFELD_UPDATE_FEED").is_some() {
            None
        } else if channel == Channel::Dev || cfg!(debug_assertions) {
            Some("Development builds don't update themselves.".to_string())
        } else if version.starts_with("0.0.0") {
            Some("This build has no release version, so it can't be updated.".to_string())
        } else {
            None
        };
        Updates {
            state: Mutex::new(UpdateState::initial(&version, channel, disabled)),
            update: Mutex::new(None),
            bytes: Mutex::new(None),
            busy: AtomicBool::new(false),
            installing: AtomicBool::new(false),
        }
    }

    /// The current state.
    pub fn state(&self) -> UpdateState {
        self.state.lock().expect("lock").clone()
    }

    fn set(&self, app: &AppHandle, f: impl FnOnce(&UpdateState) -> UpdateState) -> UpdateState {
        let new = {
            let mut s = self.state.lock().expect("lock");
            *s = f(&s);
            s.clone()
        };
        let _ = UpdateChanged(new.clone()).emit(app);
        new
    }

    /// Ask the feed. With `download`, a newer version starts downloading.
    pub async fn check(&self, app: &AppHandle, download: bool) -> UpdateState {
        let s = self.state();
        if !s.enabled || self.installing.load(Ordering::SeqCst) {
            return s;
        }
        if self.busy.swap(true, Ordering::SeqCst) {
            return s;
        }
        self.set(app, |s| s.on_check_start(now()));
        let result = self.check_feed(app, s.channel).await;
        self.busy.store(false, Ordering::SeqCst);
        let after = match result {
            Ok(Some(update)) => {
                let notes = parse_notes(
                    update.body.as_deref(),
                    &update.version,
                    update.date.map(|d| d.to_string()),
                );
                let (notes, omitted) =
                    select_notes(notes, &s.current_version, &update.version, MAX_NOTES);
                let version = update.version.clone();
                *self.update.lock().expect("lock") = Some(update);
                self.set(app, |s| {
                    s.on_update_available(&version, now(), notes, omitted)
                })
            }
            Ok(None) => self.set(app, |s| s.on_no_update(now())),
            Err(e) => self.set(app, |s| s.on_check_failure(&e, now())),
        };
        if download && after.status == machine::UpdateStatus::Available {
            return self.download(app).await;
        }
        after
    }

    async fn check_feed(
        &self,
        app: &AppHandle,
        channel: Channel,
    ) -> Result<Option<Update>, String> {
        let current = self.state().current_version;
        let updater = app
            .updater_builder()
            .endpoints(vec![feed_url(channel)?])
            .map_err(|e| e.to_string())?
            // Only ever forward: never an older version, never the same one.
            .version_comparator(move |_, release| is_newer(&release.version.to_string(), &current))
            .build()
            .map_err(|e| e.to_string())?;
        updater.check().await.map_err(|e| e.to_string())
    }

    /// Download the available update in the background (the signature is checked).
    pub async fn download(&self, app: &AppHandle) -> UpdateState {
        let Some(update) = self.update.lock().expect("lock").clone() else {
            return self.state();
        };
        if self.busy.swap(true, Ordering::SeqCst) {
            return self.state();
        }
        self.set(app, |s| s.on_download_start());
        let mut got = 0usize;
        let mut last = 0.0;
        let result = update
            .download(
                |chunk, total| {
                    got += chunk;
                    if let Some(total) = total.filter(|t| *t > 0) {
                        let p = (got as f64 / total as f64 * 100.0).floor();
                        if p > last {
                            last = p;
                            self.set(app, |s| s.on_download_progress(p));
                        }
                    }
                },
                || {},
            )
            .await;
        self.busy.store(false, Ordering::SeqCst);
        match result {
            Ok(bytes) => {
                *self.bytes.lock().expect("lock") = Some((update.version.clone(), bytes));
                self.set(app, |s| s.on_download_complete(&update.version))
            }
            Err(e) => self.set(app, |s| s.on_download_failure(&e.to_string())),
        }
    }

    /// Install the downloaded update, then restart (or just exit, when quitting).
    /// The caller has already dealt with unsaved changes.
    pub async fn install(&self, app: &AppHandle, restart: bool) -> UpdateState {
        if self.installing.load(Ordering::SeqCst) {
            return self.state();
        }
        // Check once more: a newer release may have come out since the download.
        let s = self.check(app, false).await;
        if s.available_version.is_some() && s.available_version != s.downloaded_version {
            let s = self.download(app).await;
            if s.status != machine::UpdateStatus::Downloaded {
                return s;
            }
        }
        if self.installing.swap(true, Ordering::SeqCst) {
            return self.state();
        }
        let (Some(update), Some((version, bytes))) = (
            self.update.lock().expect("lock").clone(),
            self.bytes.lock().expect("lock").clone(),
        ) else {
            self.installing.store(false, Ordering::SeqCst);
            return self.state();
        };
        if version != update.version {
            self.installing.store(false, Ordering::SeqCst);
            return self.set(app, |s| {
                s.on_install_failure("the downloaded update doesn't match the feed; try again")
            });
        }
        // Reopen exactly where the user was, and never look frozen.
        {
            use tauri_plugin_window_state::{AppHandleExt, StateFlags};
            let _ = app.save_window_state(StateFlags::all() - StateFlags::VISIBLE);
        }
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.hide();
        }
        match update.install(&bytes) {
            Ok(()) => {
                if restart {
                    app.restart();
                }
                self.state()
            }
            Err(e) => {
                self.installing.store(false, Ordering::SeqCst);
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                }
                self.set(app, |s| s.on_install_failure(&e.to_string()))
            }
        }
    }

    /// When the app quits with an update downloaded, install it (no restart).
    pub fn install_on_exit(&self, app: &AppHandle) {
        if self.state().status == machine::UpdateStatus::Downloaded
            && !self.installing.load(Ordering::SeqCst)
        {
            tauri::async_runtime::block_on(self.install(app, false));
        }
    }

    /// Check soon after startup, then every few hours, downloading in the background.
    pub fn start(app: &AppHandle) {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(FIRST_CHECK);
            loop {
                let u = app.state::<Updates>();
                if !u.state().enabled {
                    return;
                }
                tauri::async_runtime::block_on(u.check(&app, true));
                std::thread::sleep(CHECK_EVERY);
            }
        });
    }
}
