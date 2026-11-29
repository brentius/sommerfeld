// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// The window chrome, laid out like an EDA tool: a menu bar, a toolbar of
// icons, display options on the left of the canvas and tools on its right,
// and a status bar with the cursor's coordinates. Every menu item is also a
// command in the palette (Ctrl+K).

import { useEffect, useRef, useState } from "react";
import { Icon, type IconName } from "./Icon";
import { useCursor, useViewState } from "../viewstate";
import { sig, unitFactor } from "../util";

export type Command = {
  id: string;
  title: string;
  keys?: string;
  icon?: IconName;
  run: () => void;
  enabled?: boolean;
  checked?: boolean;
};

export type MenuItem = Command | "-";
export type Menu = { title: string; items: MenuItem[] };

/** The menu bar: click a title to open it; while one is open, hovering another switches. */
export function MenuBar({ menus }: { menus: Menu[] }) {
  const [open, setOpen] = useState<number | null>(null);
  const bar = useRef<HTMLElement>(null);
  useEffect(() => {
    if (open === null) return;
    const close = (e: MouseEvent) => {
      if (!bar.current?.contains(e.target as Node)) setOpen(null);
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setOpen(null);
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", esc);
    };
  }, [open]);
  return (
    <nav className="menubar" ref={bar} role="menubar">
      {menus.map((m, i) => (
        <div key={m.title} className="menu">
          <button
            className={`menu-title ${open === i ? "open" : ""}`}
            role="menuitem"
            aria-haspopup="true"
            aria-expanded={open === i}
            onMouseDown={(e) => (e.preventDefault(), setOpen(open === i ? null : i))}
            onMouseEnter={() => open !== null && setOpen(i)}
          >
            {m.title}
          </button>
          {open === i && (
            <ul className="menu-items" role="menu">
              {m.items.map((it, k) =>
                it === "-" ? (
                  <li key={k} className="menu-sep" role="separator" />
                ) : (
                  <li key={it.id} role="menuitem">
                    <button
                      disabled={it.enabled === false}
                      onClick={() => {
                        setOpen(null);
                        it.run();
                      }}
                    >
                      <span className="menu-check">{it.checked ? "✓" : it.icon ? <Icon name={it.icon} size={14} /> : ""}</span>
                      <span className="menu-label">{it.title}</span>
                      <span className="menu-keys">{it.keys}</span>
                    </button>
                  </li>
                ),
              )}
            </ul>
          )}
        </div>
      ))}
    </nav>
  );
}

/** An icon button for the toolbars. */
export function ToolButton({ cmd, active }: { cmd: Command; active?: boolean }) {
  return (
    <button
      className={`tbtn ${active || cmd.checked ? "on" : ""}`}
      onClick={cmd.run}
      disabled={cmd.enabled === false}
      title={cmd.keys ? `${cmd.title} (${cmd.keys})` : cmd.title}
      aria-label={cmd.title}
      aria-pressed={active ?? cmd.checked}
    >
      <Icon name={cmd.icon ?? "help"} size={18} />
    </button>
  );
}

/** The cursor position on the work plane, and the grid, in the design unit. */
export function CursorReadout({ units }: { units: string }) {
  const p = useCursor();
  const { grid } = useViewState();
  const f = unitFactor(units);
  const fmt = (x: number) => sig(x / f, 5).padStart(8, " ");
  return (
    <span className="readout mono">
      {p ? (
        <>
          X {fmt(p[0])} &nbsp;Y {fmt(p[1])} &nbsp;Z {fmt(p[2])}
        </>
      ) : (
        <span className="muted">X — Y — Z —</span>
      )}{" "}
      {units}
      {grid > 0 && <span className="muted"> &nbsp;grid {sig(grid / f, 3)} {units}</span>}
    </span>
  );
}
