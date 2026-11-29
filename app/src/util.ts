// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// Small helpers shared by the panels. Values from the core are SI; these only
// format them for display and turn slider positions back into expressions.

const LENGTH: Record<string, number> = { m: 1, cm: 1e-2, mm: 1e-3, um: 1e-6, in: 0.0254, ft: 0.3048 };

/** Metres per design unit. */
export function unitFactor(units: string): number {
  return LENGTH[units] ?? 1;
}

/** Format `x` with up to `sig` significant digits. */
export function sig(x: number, digits = 5): string {
  if (!Number.isFinite(x)) return String(x);
  if (x === 0) return "0";
  const s = x.toPrecision(digits);
  return s.includes("e") ? s : String(Number(s));
}

/** A length in metres, in the design's unit. */
export function length(m: number, units: string): string {
  const f = LENGTH[units] ?? 1;
  return `${sig(m / f)} ${units}`;
}

/** A frequency in hertz. */
export function frequency(hz: number): string {
  if (hz >= 1e9) return `${sig(hz / 1e9)} GHz`;
  if (hz >= 1e6) return `${sig(hz / 1e6)} MHz`;
  if (hz >= 1e3) return `${sig(hz / 1e3)} kHz`;
  return `${sig(hz)} Hz`;
}

/**
 * The expression a slider at SI value `v` writes for a parameter of the given
 * dimension: lengths in the design unit, angles in degrees, frequencies in MHz.
 */
export function sliderExpression(v: number, dimension: string, units: string): string {
  switch (dimension) {
    case "length":
      return `${sig(v / (LENGTH[units] ?? 1), 6)} ${units}`;
    case "angle":
      return `${sig((v * 180) / Math.PI, 6)} deg`;
    case "frequency":
      return `${sig(v / 1e6, 6)} MHz`;
    default:
      return sig(v, 6);
  }
}

/** Convert a UTF-8 byte offset in `text` to a JavaScript string index. */
export function byteToIndex(text: string, byte: number): number {
  let bytes = 0;
  let i = 0;
  while (i < text.length && bytes < byte) {
    const cp = text.codePointAt(i)!;
    bytes += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
    i += cp >= 0x10000 ? 2 : 1;
  }
  return i;
}
