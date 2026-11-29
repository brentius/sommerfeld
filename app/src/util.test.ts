// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

import { describe, expect, it } from "vitest";
import { byteToIndex, diffRange, frequency, gridStep, length, sig, sliderExpression, toToml, unquote } from "./util";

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

describe("fields", () => {
  it("turns typed values into TOML", () => {
    expect(toToml("12")).toBe("12");
    expect(toToml("-1.5e3")).toBe("-1.5e3");
    expect(toToml("0.25*lambda")).toBe('"0.25*lambda"');
    expect(toToml('"@feed"')).toBe('"@feed"');
    expect(toToml("@feed")).toBe('"@feed"');
    expect(toToml("[0, 0, h]")).toBe('[0, 0, "h"]');
    expect(toToml('[0, "a, b", max(h, 2)]')).toBe('[0, "a, b", "max(h, 2)"]');
    expect(toToml("[]")).toBe("[]");
  });

  it("shows plain strings without quotes, and round-trips them", () => {
    for (const src of ['"@feed"', '"wire_r"', '"0.25*lambda"', '"copper"']) {
      expect(unquote(src)).not.toContain('"');
      expect(toToml(unquote(src))).toBe(src);
    }
    // Kept as written where unquoting would change the meaning.
    for (const src of ['"12"', '""', '"true"', '"a\\"b"', '[0, 0, "h"]', "12"]) expect(unquote(src)).toBe(src);
  });
});

describe("text sync", () => {
  it("finds the smallest change", () => {
    expect(diffRange("abcdef", "abXdef")).toEqual({ from: 2, to: 3, insert: "X" });
    expect(diffRange("aaa", "aaaa")).toEqual({ from: 3, to: 3, insert: "a" });
    expect(diffRange("same", "same")).toEqual({ from: 4, to: 4, insert: "" });
    expect(diffRange("abc", "")).toEqual({ from: 0, to: 3, insert: "" });
  });
});

describe("grid", () => {
  it("picks round steps in the design unit", () => {
    expect(gridStep(0.0183, 1e-3)).toBeCloseTo(0.02);
    expect(gridStep(0.0042, 1e-3)).toBeCloseTo(0.005);
    expect(gridStep(0.0012, 1e-3)).toBeCloseTo(0.001);
    expect(gridStep(3.1, 1)).toBeCloseTo(2);
  });
});
