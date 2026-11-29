// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

import { useStore } from "../store";

const ICON: Record<string, string> = { error: "⛔", warning: "⚠", info: "ℹ" };

/** The model checks and other diagnostics; clicking one jumps to it in the text. */
export function Problems({ onJump }: { onJump: (start: number, end: number) => void }) {
  const { project } = useStore();
  const diags = project?.diagnostics ?? [];
  if (!diags.length) return <p className="muted pad">No problems.</p>;
  return (
    <ul className="problems">
      {diags.map((d, i) => (
        <li key={i} className={`problem ${d.severity}`} onClick={() => d.span && onJump(d.span.start, d.span.end)} title={d.why}>
          <span className="icon">{ICON[d.severity]}</span>
          <span className="code mono">{d.code}</span>
          <span className="msg">{d.message}</span>
          {d.span && <span className="muted mono"> line {d.span.line}</span>}
          {d.help && <div className="help muted">{d.help}</div>}
        </li>
      ))}
    </ul>
  );
}
