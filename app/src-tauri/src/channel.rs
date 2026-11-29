// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Release channels (spec section 9.6). Each channel is a separate app
//! identity (name, bundle id, icon, data folder and terminal command; see
//! `assets/<channel>/`), so stable and nightly install side by side.

use serde::{Deserialize, Serialize};
use specta::Type;

/// A release channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
// `Channel` is a Tauri Specta runtime name.
#[serde(rename = "ReleaseChannel")]
pub enum Channel {
    /// Releases promoted from a nightly that people have already run.
    Stable,
    /// Built automatically from `main`.
    Nightly,
    /// A local development build: no updates.
    Dev,
}

impl Channel {
    /// The channel of a build, from its bundle identifier.
    pub fn from_identifier(id: &str) -> Channel {
        if id.ends_with(".nightly") {
            Channel::Nightly
        } else if id.ends_with(".dev") {
            Channel::Dev
        } else {
            Channel::Stable
        }
    }

    /// The channel's name in feeds and settings.
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Nightly => "nightly",
            Channel::Dev => "dev",
        }
    }

    /// The terminal command the app sets up for this channel.
    pub fn command(self) -> &'static str {
        match self {
            Channel::Stable => "sommerfeld",
            Channel::Nightly => "sommerfeld-nightly",
            Channel::Dev => "sommerfeld-dev",
        }
    }

    /// The channel a version belongs to: `0.1.0-nightly.20261129.3` is nightly.
    pub fn of_version(version: &str) -> Channel {
        if version.contains("-nightly.") || version.contains("-preview.") {
            Channel::Nightly
        } else {
            Channel::Stable
        }
    }
}
