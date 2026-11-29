// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// A crashed UI reloads itself, a limited number of times (spec section 9.5,
// item 11). The design lives in the core, not in the page, so a reload loses
// nothing: the window comes back with the same text and undo history.

import { Component, type ReactNode } from "react";
import { commands } from "../bindings";

const KEY = "sommerfeld-ui-reloads";
/** At most this many automatic reloads per minute; then the user decides. */
const MAX_RELOADS = 3;

/** Record a reload now, and say whether another automatic one is allowed. */
export function allowReload(now: number, storage: Pick<Storage, "getItem" | "setItem"> | null): boolean {
  let recent: number[] = [];
  try {
    recent = JSON.parse(storage?.getItem(KEY) ?? "[]").filter((t: unknown) => typeof t === "number" && now - t < 60_000);
  } catch {
    recent = [];
  }
  if (recent.length >= MAX_RELOADS) return false;
  try {
    storage?.setItem(KEY, JSON.stringify([...recent, now]));
  } catch {
    // Without storage, still allow a reload; the cap then can't apply.
  }
  return true;
}

function session(): Storage | null {
  try {
    return window.sessionStorage;
  } catch {
    return null;
  }
}

type State = { error: Error | null; auto: boolean };

export class Recover extends Component<{ children: ReactNode }, State> {
  state: State = { error: null, auto: false };

  static getDerivedStateFromError(error: Error): State {
    return { error, auto: false };
  }

  componentDidCatch(error: Error) {
    console.error("the window crashed:", error);
    // Make sure the window is visible, even if the crash came before the first frame.
    commands.appReady().catch(() => {});
    if (allowReload(Date.now(), session())) {
      this.setState({ auto: true });
      setTimeout(() => window.location.reload(), 800);
    }
  }

  render() {
    const { error, auto } = this.state;
    if (!error) return this.props.children;
    const details = `${error.name}: ${error.message}\n${error.stack ?? ""}`;
    return (
      <div className="recover" role="alert">
        <h2>Sommerfeld's window hit an error</h2>
        {auto ? (
          <p>Reloading the window. Your design is safe: it's kept outside the window.</p>
        ) : (
          <>
            <p>It has reloaded several times in the last minute, so it stopped trying. Your design is safe: it's kept outside the window.</p>
            <p>
              <button onClick={() => window.location.reload()}>Reload the window</button>{" "}
              <button onClick={() => navigator.clipboard?.writeText(details).catch(() => {})}>Copy diagnostics</button>
            </p>
          </>
        )}
        <pre className="muted">{details}</pre>
      </div>
    );
  }
}
