// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// What the 3D view shows and which tool is active. Shared by the toolbars,
// the menus, the 3D view and the status bar (the cursor position).

import { createContext, useContext, useMemo, useState, useSyncExternalStore } from "react";

export type ViewName = "3d" | "front" | "side" | "top";
export type Tool = "select" | "wire";
export type Display = { grid: boolean; axes: boolean; points: boolean; ticks: boolean; currents: boolean; pattern: boolean };
export type V3 = [number, number, number];

export type ViewState = {
  view: ViewName;
  setView: (v: ViewName) => void;
  /** Bumped to frame the whole model. */
  fit: number;
  zoomFit: () => void;
  display: Display;
  toggle: (k: keyof Display) => void;
  tool: Tool;
  setTool: (t: Tool) => void;
  /** The grid cell (metres), for the status bar. */
  grid: number;
  setGrid: (g: number) => void;
};

export const ViewContext = createContext<ViewState | null>(null);

export function useViewState(): ViewState {
  const v = useContext(ViewContext);
  if (!v) throw new Error("no view state");
  return v;
}

const DISPLAY_KEY = "sommerfeld-display";

function loadDisplay(): Display {
  const d: Display = { grid: true, axes: true, points: true, ticks: true, currents: true, pattern: false };
  try {
    return { ...d, ...JSON.parse(localStorage.getItem(DISPLAY_KEY) ?? "{}") };
  } catch {
    return d;
  }
}

export function useViewStateRoot(): ViewState {
  const [view, setView] = useState<ViewName>("3d");
  const [fit, setFit] = useState(0);
  const [display, setDisplay] = useState<Display>(loadDisplay);
  const [tool, setTool] = useState<Tool>("select");
  const [grid, setGrid] = useState(0);
  return useMemo(
    () => ({
      view,
      setView,
      fit,
      zoomFit: () => setFit((n) => n + 1),
      display,
      toggle: (k: keyof Display) =>
        setDisplay((d) => {
          const next = { ...d, [k]: !d[k] };
          try {
            localStorage.setItem(DISPLAY_KEY, JSON.stringify(next));
          } catch {
            // Not remembered; fine.
          }
          return next;
        }),
      tool,
      setTool,
      grid,
      setGrid,
    }),
    [view, fit, display, tool, grid],
  );
}

/** The work plane of a view: where the cursor is read and wires are placed. */
export function workPlane(view: ViewName): { normal: V3; label: string } {
  switch (view) {
    case "front":
      return { normal: [0, 1, 0], label: "XZ" };
    case "side":
      return { normal: [1, 0, 0], label: "YZ" };
    default:
      return { normal: [0, 0, 1], label: "XY" };
  }
}

// The cursor on the work plane (metres), or null when it's off the view. A
// tiny store of its own: it changes on every mouse move, and only the status
// bar reads it, so it must not re-render the whole window.
let cursor: V3 | null = null;
const listeners = new Set<() => void>();
export const cursorStore = {
  get(): V3 | null {
    return cursor;
  },
  set(p: V3 | null) {
    cursor = p;
    listeners.forEach((l) => l());
  },
  subscribe(l: () => void) {
    listeners.add(l);
    return () => void listeners.delete(l);
  },
};
export function useCursor(): V3 | null {
  return useSyncExternalStore(cursorStore.subscribe, () => cursor);
}
