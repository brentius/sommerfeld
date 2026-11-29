// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

import { describe, expect, it } from "vitest";
import { niceTicks } from "./Plots";

describe("plot ticks", () => {
  it("covers the range with round steps", () => {
    expect(niceTicks(902e6, 928e6, 5)).toEqual([905e6, 910e6, 915e6, 920e6, 925e6]);
    expect(niceTicks(1, 3.2, 4)).toEqual([1, 1.5, 2, 2.5, 3]);
    expect(niceTicks(-12, 12, 4)).toEqual([-10, -5, 0, 5, 10]);
    expect(niceTicks(5, 5)).toEqual([5]);
  });
});
