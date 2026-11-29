// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// A spreadsheet of every wire: cells accept expressions (spec section 9.2).

import { useStore } from "../store";
import { length } from "../util";
import { toToml, unquote } from "../util";
import { FieldInput } from "./Inspector";

const COLUMNS = ["from", "to", "radius", "segments", "material"];

export function Table() {
  const { project, actions, selection, select } = useStore();
  if (!project) return null;
  const add = () => {
    let n = project.elements.filter((e) => e.kind === "wire").length + 1;
    while (project.elements.some((e) => e.id === `wire${n}`)) n++;
    const id = `wire${n}`;
    void actions.edit({
      kind: "add_entry",
      table: "wire",
      fields: [
        ["id", JSON.stringify(id)],
        ["from", "[0, 0, 0]"],
        ["to", "[0, 0, \"0.25*lambda\"]"],
        ["radius", "\"1 mm\""],
      ],
    }).then(() => select({ kind: "element", id }));
  };
  return (
    <div className={`table-wrap ${project.stale ? "stale" : ""}`}>
      <table className="grid">
        <thead>
          <tr>
            <th>id</th>
            <th>kind</th>
            {COLUMNS.map((c) => (
              <th key={c}>{c}</th>
            ))}
            <th>length</th>
          </tr>
        </thead>
        <tbody>
          {project.elements.map((e) => {
            const sel = selection?.kind === "element" && selection.id === e.id;
            return (
              <tr key={e.id} className={sel ? "selected" : ""} onClick={() => select({ kind: "element", id: e.id })}>
                <td className="mono">{e.id}</td>
                <td>{e.kind}</td>
                {e.copy_of && (
                  <td colSpan={COLUMNS.length} className="muted copy-note">
                    copy of <span className="mono">{e.copy_of}</span>, made by a transform · {e.segments} segments
                  </td>
                )}
                {!e.copy_of && COLUMNS.map((c) => {
                  const f = e.fields.find((x) => x.key === c);
                  if (!f && e.kind !== "wire") return <td key={c} />;
                  return (
                    <td key={c}>
                      <FieldInput
                        label={`${e.id} ${c}`}
                        value={f ? unquote(f.source) : ""}
                        placeholder={c === "segments" ? `auto (${e.segments})` : c === "material" ? "perfect" : ""}
                        onCommit={(v) =>
                          v.trim() === ""
                            ? // An emptied cell goes back to its default (automatic segments, perfect conductor).
                              actions.edit({ kind: "remove_field", table: e.kind, id: e.id, key: c })
                            : actions.edit({ kind: "set_field", table: e.kind, id: e.id, key: c, value: toToml(v) })
                        }
                      />
                    </td>
                  );
                })}
                <td className="muted mono">{length(e.length, project.units)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <button className="add-row" onClick={add}>
        + Add wire
      </button>
    </div>
  );
}
