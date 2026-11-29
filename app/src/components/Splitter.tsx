// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// Resizable panels: drag the gap between two panels; double-click resets it.
// Sizes are remembered per window (local storage, a convenience only).

import { useCallback, useEffect, useState } from "react";

export type PanelSizes = { left: number; right: number; bottom: number };

const KEY = "sommerfeld-panels";
export const DEFAULT_SIZES: PanelSizes = { left: 260, right: 300, bottom: 320 };
const LIMITS: Record<keyof PanelSizes, [number, number]> = { left: [180, 520], right: [220, 560], bottom: [140, 900] };

export function clampSize(key: keyof PanelSizes, v: number): number {
  const [lo, hi] = LIMITS[key];
  return Math.round(Math.min(hi, Math.max(lo, v)));
}

function load(): PanelSizes {
  try {
    const s = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    return {
      left: clampSize("left", Number(s.left) || DEFAULT_SIZES.left),
      right: clampSize("right", Number(s.right) || DEFAULT_SIZES.right),
      bottom: clampSize("bottom", Number(s.bottom) || DEFAULT_SIZES.bottom),
    };
  } catch {
    return DEFAULT_SIZES;
  }
}

export function usePanelSizes(): [PanelSizes, (key: keyof PanelSizes, v: number) => void] {
  const [sizes, setSizes] = useState<PanelSizes>(load);
  useEffect(() => {
    try {
      localStorage.setItem(KEY, JSON.stringify(sizes));
    } catch {
      // Storage may be unavailable; the sizes then last for this session.
    }
  }, [sizes]);
  const set = useCallback((key: keyof PanelSizes, v: number) => setSizes((s) => ({ ...s, [key]: clampSize(key, v) })), []);
  return [sizes, set];
}

/**
 * A drag handle between panels. `sign` says which way the panel grows: +1 when
 * dragging right/down grows it (the left panel), -1 for the right and bottom ones.
 */
export function Splitter({
  axis,
  value,
  sign,
  onChange,
  onReset,
  label,
}: {
  axis: "x" | "y";
  value: number;
  sign: 1 | -1;
  onChange: (v: number) => void;
  onReset: () => void;
  label: string;
}) {
  const [dragging, setDragging] = useState(false);
  return (
    <div
      className={`splitter ${axis} ${dragging ? "dragging" : ""}`}
      role="separator"
      aria-orientation={axis === "x" ? "vertical" : "horizontal"}
      aria-label={label}
      title="Drag to resize; double-click to reset"
      onDoubleClick={onReset}
      onPointerDown={(e) => {
        e.preventDefault();
        const start = axis === "x" ? e.clientX : e.clientY;
        const from = value;
        setDragging(true);
        const move = (ev: PointerEvent) => onChange(from + sign * ((axis === "x" ? ev.clientX : ev.clientY) - start));
        const up = () => {
          setDragging(false);
          window.removeEventListener("pointermove", move);
          window.removeEventListener("pointerup", up);
        };
        window.addEventListener("pointermove", move);
        window.addEventListener("pointerup", up);
      }}
    />
  );
}
