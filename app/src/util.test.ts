// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

import { describe, expect, it } from "vitest";
import { byteToIndex, frequency, length, sig, sliderExpression } from "./util";

describe("formatting", () => {
  it("formats numbers and units", () => {
    expect(sig(81.91050771, 4)).toBe("81.91");
    expect(length(0.0819145, "mm")).toBe("81.915 mm");
    expect(frequency(915e6)).toBe("915 MHz");
  });

  it("writes slider expressions in friendly units", () => {
    expect(sliderExpression(0.0015, "length", "mm")).toBe("1.5 mm");
    expect(sliderExpression(Math.PI / 4, "angle", "m")).toBe("45 deg");
    expect(sliderExpression(2.5, "a plain number", "m")).toBe("2.5");
  });

  it("maps UTF-8 byte offsets to string indices", () => {
    const t = "name = \"λ/4\" # µ";
    // 'λ' is 2 bytes in UTF-8, one UTF-16 unit.
    expect(byteToIndex(t, 8)).toBe(8);
    expect(byteToIndex(t, 10)).toBe(9);
    expect(byteToIndex("abc", 99)).toBe(3);
  });
});
