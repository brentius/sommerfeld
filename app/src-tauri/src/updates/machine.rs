// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The update state machine (spec section 9.6), ported from T3 Code's
//! `apps/desktop/src/updates/updateMachine.ts`: one explicit state, changed
//! only by these pure transitions, so every rule is testable.
//!
//! `disabled -> checking -> up_to_date | available -> downloading -> downloaded`,
//! plus `error` with `can_retry`. The rules that matter most:
//! - a finished download is never thrown away by a later failed check;
//! - a failed download falls back to "available" when there is one, so it can be retried.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::channel::Channel;

/// Where the updater is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStatus {
    /// Updates are off (a development build, or turned off).
    Disabled,
    /// Asking the update feed.
    Checking,
    /// Nothing newer.
    UpToDate,
    /// A newer version exists and hasn't been downloaded.
    Available,
    /// Downloading it.
    Downloading,
    /// Downloaded: installs on quit, or on "Restart to update".
    Downloaded,
    /// Something failed; see `message`.
    Error,
}

/// Which step failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ErrorContext {
    /// Asking the feed.
    Check,
    /// Downloading.
    Download,
    /// Installing.
    Install,
}

/// The notes of one release.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
pub struct ReleaseNote {
    /// Its version.
    pub version: String,
    /// When it was published (ISO 8601), if known.
    pub date: Option<String>,
    /// The notes (Markdown).
    pub body: String,
}

/// Everything the UI shows about updates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
pub struct UpdateState {
    /// Whether this build updates itself at all.
    pub enabled: bool,
    /// Why not, when it doesn't.
    pub disabled_reason: Option<String>,
    /// The state.
    pub status: UpdateStatus,
    /// This build's channel (and the feed it follows).
    pub channel: Channel,
    /// This build's version.
    pub current_version: String,
    /// The newest version on the feed, when newer than this one.
    pub available_version: Option<String>,
    /// The version downloaded and ready to install.
    pub downloaded_version: Option<String>,
    /// Notes of the releases between this version and the new one, newest first.
    pub release_notes: Vec<ReleaseNote>,
    /// How many more releases there are beyond `release_notes`.
    pub omitted_release_count: u32,
    /// Download progress, 0 to 100.
    pub download_percent: Option<f64>,
    /// When the feed was last asked (seconds since 1970).
    pub checked_at: Option<f64>,
    /// An error or status message.
    pub message: Option<String>,
    /// Which step failed.
    pub error_context: Option<ErrorContext>,
    /// Whether "Retry" makes sense.
    pub can_retry: bool,
}

impl UpdateState {
    /// The state at startup.
    pub fn initial(
        current_version: &str,
        channel: Channel,
        disabled_reason: Option<String>,
    ) -> Self {
        UpdateState {
            enabled: disabled_reason.is_none(),
            status: if disabled_reason.is_none() {
                UpdateStatus::UpToDate
            } else {
                UpdateStatus::Disabled
            },
            disabled_reason,
            channel,
            current_version: current_version.to_string(),
            available_version: None,
            downloaded_version: None,
            release_notes: Vec::new(),
            omitted_release_count: 0,
            download_percent: None,
            checked_at: None,
            message: None,
            error_context: None,
            can_retry: false,
        }
    }

    /// A check starts. A downloaded update keeps its notes and stays complete.
    pub fn on_check_start(&self, now: f64) -> Self {
        let has_download = self.downloaded_version.is_some();
        UpdateState {
            status: UpdateStatus::Checking,
            checked_at: Some(now),
            release_notes: if has_download {
                self.release_notes.clone()
            } else {
                Vec::new()
            },
            omitted_release_count: if has_download {
                self.omitted_release_count
            } else {
                0
            },
            message: None,
            download_percent: if has_download { Some(100.0) } else { None },
            error_context: None,
            can_retry: false,
            ..self.clone()
        }
    }

    /// A check failed. A finished download is never lost to a failed check.
    pub fn on_check_failure(&self, message: &str, now: f64) -> Self {
        if self.downloaded_version.is_some() {
            return UpdateState {
                status: UpdateStatus::Downloaded,
                message: None,
                checked_at: Some(now),
                download_percent: Some(100.0),
                error_context: None,
                can_retry: true,
                ..self.clone()
            };
        }
        UpdateState {
            status: UpdateStatus::Error,
            message: Some(message.to_string()),
            checked_at: Some(now),
            download_percent: None,
            error_context: Some(ErrorContext::Check),
            can_retry: true,
            ..self.clone()
        }
    }

    /// The feed has a newer `version`.
    pub fn on_update_available(
        &self,
        version: &str,
        now: f64,
        notes: Vec<ReleaseNote>,
        omitted: u32,
    ) -> Self {
        let is_downloaded = self.downloaded_version.as_deref() == Some(version);
        let keep_notes = is_downloaded && notes.is_empty();
        UpdateState {
            status: if is_downloaded {
                UpdateStatus::Downloaded
            } else {
                UpdateStatus::Available
            },
            available_version: Some(version.to_string()),
            downloaded_version: if is_downloaded {
                Some(version.to_string())
            } else {
                None
            },
            release_notes: if keep_notes {
                self.release_notes.clone()
            } else {
                notes
            },
            omitted_release_count: if keep_notes {
                self.omitted_release_count
            } else {
                omitted
            },
            download_percent: if is_downloaded { Some(100.0) } else { None },
            checked_at: Some(now),
            message: None,
            error_context: None,
            can_retry: is_downloaded,
            ..self.clone()
        }
    }

    /// The feed has nothing newer. A downloaded update stays ready.
    pub fn on_no_update(&self, now: f64) -> Self {
        if let Some(v) = &self.downloaded_version {
            return UpdateState {
                status: UpdateStatus::Downloaded,
                available_version: Some(v.clone()),
                download_percent: Some(100.0),
                checked_at: Some(now),
                message: None,
                error_context: None,
                can_retry: true,
                ..self.clone()
            };
        }
        UpdateState {
            status: UpdateStatus::UpToDate,
            available_version: None,
            downloaded_version: None,
            release_notes: Vec::new(),
            omitted_release_count: 0,
            download_percent: None,
            checked_at: Some(now),
            message: None,
            error_context: None,
            can_retry: false,
            ..self.clone()
        }
    }

    /// Downloading starts.
    pub fn on_download_start(&self) -> Self {
        UpdateState {
            status: UpdateStatus::Downloading,
            download_percent: Some(0.0),
            message: None,
            error_context: None,
            can_retry: false,
            ..self.clone()
        }
    }

    /// Download progress.
    pub fn on_download_progress(&self, percent: f64) -> Self {
        UpdateState {
            status: UpdateStatus::Downloading,
            download_percent: Some(percent.clamp(0.0, 100.0)),
            message: None,
            error_context: None,
            can_retry: false,
            ..self.clone()
        }
    }

    /// The download failed: back to "available" (retry) when there is one.
    pub fn on_download_failure(&self, message: &str) -> Self {
        let has_available = self.available_version.is_some();
        UpdateState {
            status: if has_available {
                UpdateStatus::Available
            } else {
                UpdateStatus::Error
            },
            message: Some(message.to_string()),
            download_percent: None,
            error_context: Some(ErrorContext::Download),
            can_retry: has_available,
            ..self.clone()
        }
    }

    /// The download finished and its signature checked out.
    pub fn on_download_complete(&self, version: &str) -> Self {
        UpdateState {
            status: UpdateStatus::Downloaded,
            available_version: Some(version.to_string()),
            downloaded_version: Some(version.to_string()),
            download_percent: Some(100.0),
            message: None,
            error_context: None,
            can_retry: true,
            ..self.clone()
        }
    }

    /// Installing failed: the download is still there to retry.
    pub fn on_install_failure(&self, message: &str) -> Self {
        UpdateState {
            status: UpdateStatus::Downloaded,
            message: Some(message.to_string()),
            error_context: Some(ErrorContext::Install),
            can_retry: true,
            ..self.clone()
        }
    }
}

/// Whether `a` is a newer version than `b` (semantic versioning; nightly
/// prerelease numbers compare numerically). Unparsable versions are never newer.
pub fn is_newer(a: &str, b: &str) -> bool {
    match (semver::Version::parse(a), semver::Version::parse(b)) {
        (Ok(a), Ok(b)) => a > b,
        _ => false,
    }
}

/// The release notes carried by the update feed. The release workflow writes
/// a JSON list of recent releases (`[{version, date, body}]`); anything else
/// is taken as the notes of `version` alone.
pub fn parse_notes(body: Option<&str>, version: &str, date: Option<String>) -> Vec<ReleaseNote> {
    let Some(body) = body.map(str::trim).filter(|b| !b.is_empty()) else {
        return Vec::new();
    };
    match serde_json::from_str::<Vec<ReleaseNote>>(body) {
        Ok(list) => list,
        Err(_) => vec![ReleaseNote {
            version: version.to_string(),
            date,
            body: body.to_string(),
        }],
    }
}

/// The notes to show when updating from `current` to `target`: the releases
/// after `current` up to `target`, newest first, at most `max`, and how many
/// more were left out ("...and 3 more releases").
pub fn select_notes(
    mut notes: Vec<ReleaseNote>,
    current: &str,
    target: &str,
    max: usize,
) -> (Vec<ReleaseNote>, u32) {
    notes.retain(|n| is_newer(&n.version, current) && !is_newer(&n.version, target));
    notes.sort_by(|a, b| {
        let (va, vb) = (
            semver::Version::parse(&a.version),
            semver::Version::parse(&b.version),
        );
        match (va, vb) {
            (Ok(a), Ok(b)) => b.cmp(&a),
            _ => std::cmp::Ordering::Equal,
        }
    });
    notes.dedup_by(|a, b| a.version == b.version);
    let omitted = notes.len().saturating_sub(max) as u32;
    notes.truncate(max);
    (notes, omitted)
}
