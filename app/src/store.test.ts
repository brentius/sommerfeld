// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

import { describe, expect, it } from "vitest";
import { mergeView, type Project } from "./store";

const seg = { element: 0, start: [0, 0, 0], end: [0, 0, 1], radius: 0.001 };

function view(over: Partial<Project>): Project {
  return {
    path: "/d/a.sfd", name: "a", text: "", dirty: false, can_undo: false, can_redo: false, external_change: false,
    resolved: true, diagnostics: [], units: "m", frequency: 1e8, f_max: 1e8, params: [], points: [], elements: [],
    entries: [], ground: "", segments: [seg], engine: null, engine_checked: true, stale: false, ...over,
  } as Project;
}

describe("mergeView", () => {
  it("keeps the last valid geometry while the text has errors", () => {
    const prev = view({});
    const broken = view({ resolved: false, segments: [], text: "oops", diagnostics: [] });
    const m = mergeView(prev, broken);
    expect(m.stale).toBe(true);
    expect(m.segments).toEqual([seg]);
    expect(m.text).toBe("oops");
  });

  it("drops it when another design is opened", () => {
    const m = mergeView(view({}), view({ path: "/d/b.sfd", resolved: false, segments: [] }));
    expect(m.stale).toBe(false);
    expect(m.segments).toEqual([]);
  });

  it("takes a resolved view as is", () => {
    expect(mergeView(view({ stale: true }), view({ segments: [] })).stale).toBe(false);
  });
});
