// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

import { describe, expect, it } from "vitest";
import { allowReload } from "./Recover";

function memory() {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) };
}

describe("crash reloads", () => {
  it("allows three a minute, then stops", () => {
    const s = memory();
    expect([0, 1000, 2000, 3000].map((t) => allowReload(t, s))).toEqual([true, true, true, false]);
    // A minute later it may try again.
    expect(allowReload(61_000, s)).toBe(true);
  });

  it("survives broken or missing storage", () => {
    const s = memory();
    s.setItem("sommerfeld-ui-reloads", "{oops");
    expect(allowReload(0, s)).toBe(true);
    expect(allowReload(0, null)).toBe(true);
  });
});
