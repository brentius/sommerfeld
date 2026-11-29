// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// Solve results in the window (spec 9.2, 9.3): the latest run, the previous
// full solve (drawn as a ghost on every plot), and two pinned snapshots, A and
// B, to compare designs. The core solves; this only keeps what it sent.

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import { commands, events, type ResultsView_Serialize, type SolveMode } from "./bindings";
import type { Finite } from "./store";

export type Results = Finite<ResultsView_Serialize>;
export type Snapshot = { label: string; results: Results };

export type ResultsState = {
  /** The latest run (live or full), as far as it has got. */
  current: Results | null;
  /** The latest finished full run: what the plots show. */
  full: Results | null;
  /** The full run before it: the ghost. */
  ghost: Results | null;
  /** The latest live result (one frequency), while dragging. */
  live: Results | null;
  pins: { a: Snapshot | null; b: Snapshot | null };
  pin: (slot: "a" | "b") => void;
  unpin: (slot: "a" | "b") => void;
  solve: (mode: SolveMode) => void;
  cancel: () => void;
  /** Live mode: solve as you edit. */
  liveMode: boolean;
  setLiveMode: (on: boolean) => void;
};

export const ResultsContext = createContext<ResultsState | null>(null);

export function useResults(): ResultsState {
  const r = useContext(ResultsContext);
  if (!r) throw new Error("no results");
  return r;
}

function loadLive(): boolean {
  try {
    return localStorage.getItem("sommerfeld-live") !== "0";
  } catch {
    return true;
  }
}

export function useResultsRoot(): ResultsState {
  const [current, setCurrent] = useState<Results | null>(null);
  const [full, setFull] = useState<Results | null>(null);
  const [ghost, setGhost] = useState<Results | null>(null);
  const [live, setLive] = useState<Results | null>(null);
  const [pins, setPins] = useState<{ a: Snapshot | null; b: Snapshot | null }>({ a: null, b: null });
  const [liveMode, setLiveModeState] = useState(loadLive);
  const lastRun = useRef(0);
  const fullRef = useRef<Results | null>(null);

  useEffect(() => {
    const off = events.resultsChanged.listen((e) => {
      const r = e.payload as unknown as Results;
      // Results of an older run than one already shown are stale.
      if (r.run < lastRun.current) return;
      lastRun.current = r.run;
      setCurrent(r);
      if (r.mode === "live") {
        if (r.state === "done") setLive(r);
        return;
      }
      setLive(null);
      if (r.state === "done") {
        const prev = fullRef.current;
        if (prev && prev.run !== r.run) setGhost(prev);
        fullRef.current = r;
        setFull(r);
      }
    });
    return () => {
      off.then((f) => f());
    };
  }, []);

  const solve = useCallback((mode: SolveMode) => {
    void commands.solve(mode, null).then((run) => {
      lastRun.current = Math.max(lastRun.current, run);
    });
  }, []);

  return useMemo(
    () => ({
      current,
      full,
      ghost,
      live,
      pins,
      pin: (slot) => {
        if (!full) return;
        const n = new Date();
        setPins((p) => ({ ...p, [slot]: { label: `${slot.toUpperCase()} (${n.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })})`, results: full } }));
      },
      unpin: (slot) => setPins((p) => ({ ...p, [slot]: null })),
      solve,
      cancel: () => void commands.cancelSolve(),
      liveMode,
      setLiveMode: (on) => {
        setLiveModeState(on);
        try {
          localStorage.setItem("sommerfeld-live", on ? "1" : "0");
        } catch {
          // Not remembered.
        }
      },
    }),
    [current, full, ghost, live, pins, liveMode, solve],
  );
}

/** Series colours (validated: the reference palette's first three slots, both modes). */
export const SERIES = {
  current: "var(--series-1)",
  a: "var(--series-2)",
  b: "var(--series-3)",
};
