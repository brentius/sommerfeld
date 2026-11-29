// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The update state machine's rules (spec section 9.6).

use sommerfeld_app::channel::Channel;
use sommerfeld_app::updates::machine::*;

fn ready() -> UpdateState {
    UpdateState::initial("0.1.0-nightly.20261129.1", Channel::Nightly, None)
}

fn note(v: &str) -> ReleaseNote {
    ReleaseNote {
        version: v.into(),
        date: None,
        body: format!("notes {v}"),
    }
}

#[test]
fn a_failed_check_never_throws_away_a_download() {
    let s = ready()
        .on_check_start(1.0)
        .on_update_available(
            "0.1.0-nightly.20261130.2",
            1.0,
            vec![note("0.1.0-nightly.20261130.2")],
            0,
        )
        .on_download_start()
        .on_download_progress(50.0)
        .on_download_complete("0.1.0-nightly.20261130.2");
    // Offline at the next check: still ready, notes kept.
    let s = s.on_check_start(2.0);
    assert_eq!(s.release_notes.len(), 1);
    let s = s.on_check_failure("offline", 2.0);
    assert_eq!(s.status, UpdateStatus::Downloaded);
    assert_eq!(
        s.downloaded_version.as_deref(),
        Some("0.1.0-nightly.20261130.2")
    );
    assert!(s.message.is_none() && s.can_retry);
    // Nothing newer either: still ready.
    assert_eq!(s.on_no_update(3.0).status, UpdateStatus::Downloaded);
}

#[test]
fn a_newer_release_replaces_a_download_and_failures_can_retry() {
    let s = ready()
        .on_update_available("0.1.0-nightly.20261130.2", 1.0, vec![], 0)
        .on_download_complete("0.1.0-nightly.20261130.2");
    let s = s.on_update_available("0.1.0-nightly.20261201.3", 2.0, vec![], 0);
    assert_eq!(s.status, UpdateStatus::Available);
    assert!(s.downloaded_version.is_none());
    let s = s
        .on_download_start()
        .on_download_failure("connection reset");
    assert_eq!(s.status, UpdateStatus::Available);
    assert!(s.can_retry);
    assert_eq!(s.error_context, Some(ErrorContext::Download));
    let s = ready().on_check_failure("dns", 1.0);
    assert_eq!((s.status, s.can_retry), (UpdateStatus::Error, true));
    let s = ready()
        .on_download_complete("x")
        .on_install_failure("in use");
    assert_eq!(
        (s.status, s.error_context),
        (UpdateStatus::Downloaded, Some(ErrorContext::Install))
    );
}

#[test]
fn versions_and_notes() {
    assert!(is_newer(
        "0.1.0-nightly.20261130.10",
        "0.1.0-nightly.20261130.9"
    ));
    assert!(is_newer("0.1.0", "0.1.0-nightly.20261130.9"));
    assert!(!is_newer("0.1.0-nightly.20261130.9", "0.1.0"));
    assert!(!is_newer("garbage", "0.1.0"));
    let all: Vec<_> = (1..=9)
        .map(|i| note(&format!("0.1.0-nightly.2026113{i}.{i}")))
        .collect();
    let (shown, more) = select_notes(
        all,
        "0.1.0-nightly.20261132.2",
        "0.1.0-nightly.20261138.8",
        3,
    );
    let v: Vec<_> = shown.iter().map(|n| n.version.as_str()).collect();
    assert_eq!(
        v,
        [
            "0.1.0-nightly.20261138.8",
            "0.1.0-nightly.20261137.7",
            "0.1.0-nightly.20261136.6"
        ]
    );
    assert_eq!(more, 3);
    let json = r#"[{"version":"0.2.0","date":"2026-12-01","body":"x"}]"#;
    assert_eq!(parse_notes(Some(json), "0.2.0", None)[0].body, "x");
    assert_eq!(
        parse_notes(Some("plain"), "0.2.0", None)[0].version,
        "0.2.0"
    );
    assert!(parse_notes(Some("  "), "0.2.0", None).is_empty());
}
