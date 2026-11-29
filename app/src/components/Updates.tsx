// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// Updates (spec section 9.6): a quiet pill in the status bar, and a dialog
// that only opens when the user clicks something. The core owns the update
// state machine; this only shows it.

import { useEffect, useState } from "react";
import { commands, events, type AppInfo, type UpdateState_Serialize } from "../bindings";
import { useStore } from "../store";

export type UpdateState = UpdateState_Serialize;

const RELEASES = "https://github.com/brentius/sommerfeld/releases";

/** The update state, kept current by the core's events. */
export function useUpdates(): { state: UpdateState | null; info: AppInfo | null } {
  const [state, setState] = useState<UpdateState | null>(null);
  const [info, setInfo] = useState<AppInfo | null>(null);
  useEffect(() => {
    commands.updateState().then(setState, () => {});
    commands.appInfo().then(setInfo, () => {});
    const off = events.updateChanged.listen((e) => setState(e.payload as unknown as UpdateState));
    return () => {
      off.then((f) => f());
    };
  }, []);
  return { state, info };
}

/** The status-bar pill: nothing unless there is something to say. */
export function UpdatePill({ state, onOpen }: { state: UpdateState | null; onOpen: () => void }) {
  if (!state?.enabled) return null;
  const label =
    state.status === "downloaded"
      ? "Update ready"
      : state.status === "downloading"
        ? `Downloading update ${Math.round(state.download_percent ?? 0)}%`
        : state.status === "available"
          ? "Update available"
          : null;
  if (!label) return null;
  return (
    <button className={`pill ${state.status === "downloaded" ? "ready" : ""}`} onClick={onOpen} title="About this update">
      {label}
    </button>
  );
}

function statusLine(s: UpdateState): string {
  switch (s.status) {
    case "disabled":
      return s.disabled_reason ?? "Updates are off.";
    case "checking":
      return "Checking for updates…";
    case "up_to_date":
      return s.checked_at ? "You're up to date." : "Not checked yet.";
    case "available":
      return `Version ${s.available_version} is available.`;
    case "downloading":
      return `Downloading ${s.available_version}: ${Math.round(s.download_percent ?? 0)}%`;
    case "downloaded":
      return `Version ${s.downloaded_version} is ready. It installs when you quit, or now with "Restart to update".`;
    case "error":
      return `The update check failed: ${s.message ?? "unknown error"}`;
  }
}

/** The updates dialog. */
export function UpdatesDialog({ state, info, onClose }: { state: UpdateState | null; info: AppInfo | null; onClose: () => void }) {
  const { actions } = useStore();
  const [busy, setBusy] = useState(false);
  if (!state) return null;
  const run = (f: () => Promise<unknown>) => {
    setBusy(true);
    f().finally(() => setBusy(false));
  };
  const other = info?.channel === "nightly" ? "Sommerfeld (stable)" : "Sommerfeld Nightly";
  return (
    <div className="palette-backdrop" onClick={onClose}>
      <div className="palette updates" role="dialog" aria-label="Updates" onClick={(e) => e.stopPropagation()} onKeyDown={(e) => e.key === "Escape" && onClose()}>
        <h3>
          {info?.name ?? "Sommerfeld"} <span className="muted mono">{state.current_version}</span>
        </h3>
        <p>{statusLine(state)}</p>
        {state.message && state.status !== "error" && <p className="bad">{state.message}</p>}
        {state.release_notes.length > 0 && (
          <div className="notes">
            {state.release_notes.map((n) => (
              <section key={n.version}>
                <h4>
                  {n.version} {n.date && <span className="muted">{n.date.slice(0, 10)}</span>}
                </h4>
                <pre>{n.body.trim()}</pre>
              </section>
            ))}
            {state.omitted_release_count > 0 && (
              <p className="muted">
                …and {state.omitted_release_count} more release{state.omitted_release_count > 1 ? "s" : ""}. The full changelog: {RELEASES}
              </p>
            )}
          </div>
        )}
        <div className="actions">
          {state.status === "downloaded" && (
            <button
              disabled={busy}
              onClick={() =>
                run(async () => {
                  // Never over unsaved changes: the save prompt comes first, and cancelling it cancels the install.
                  if (await actions.confirmDiscard()) await commands.updateInstall();
                })
              }
            >
              Restart to update
            </button>
          )}
          {state.can_retry && state.status !== "downloaded" && (
            <button disabled={busy} onClick={() => run(() => (state.error_context === "download" ? commands.updateDownload() : commands.updateCheck()))}>
              Retry
            </button>
          )}
          {state.enabled && (
            <button disabled={busy || state.status === "checking" || state.status === "downloading"} onClick={() => run(() => commands.updateCheck())}>
              Check now
            </button>
          )}
          <span className="spacer" />
          <button className="link" onClick={onClose}>
            Close
          </button>
        </div>
        {info && info.channel !== "dev" && (
          <p className="muted small">
            This is the {info.channel} channel; it only ever updates forward on its own channel. {other} is a separate app that installs next to this one, from {RELEASES}.
          </p>
        )}
        {info && (
          <p className="muted small">
            Terminal command: <span className="mono">{info.command}</span>. Update checks are anonymous requests to GitHub and send nothing about you or your designs.
          </p>
        )}
      </div>
    </div>
  );
}
