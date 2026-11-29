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

/**
 * A round grid step near `approx` metres: 1, 2 or 5 times a power of ten in
 * the design unit (`factor` metres per unit). Returned in metres.
 */
export function gridStep(approx: number, factor: number): number {
  const u = approx / factor;
  const p = Math.pow(10, Math.floor(Math.log10(u)));
  const m = u / p;
  return (m < 1.5 ? 1 : m < 3.5 ? 2 : m < 7.5 ? 5 : 10) * p * factor;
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

/** A field's TOML source as shown for editing: a plain string without its quotes (`"@feed"` shows as `@feed`). */
export function unquote(source: string): string {
  const m = /^"([^"\\]*)"$/.exec(source);
  // Not when the bare text would mean something else: a number, a boolean, an array.
  const plain = m && m[1].trim() !== "" && toToml(m[1]) === source;
  return plain ? m[1] : source;
}

/**
 * TOML source for something typed into a field. Numbers, booleans and quoted
 * strings stay as typed; anything else is an expression and is quoted. Arrays
 * are converted item by item, so `[0, 0, h]` becomes `[0, 0, "h"]`.
 */
export function toToml(input: string): string {
  const t = input.trim();
  if (/^[-+]?(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?$/.test(t)) return t;
  if (t.startsWith('"') || t.startsWith("{") || t === "true" || t === "false") return t;
  if (t.startsWith("[") && t.endsWith("]")) return `[${splitTop(t.slice(1, -1)).map(toToml).join(", ")}]`;
  return JSON.stringify(t);
}

/** Split on commas that are not inside brackets, parentheses or quotes. */
function splitTop(s: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let quote: string | null = null;
  let start = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (quote) {
      if (c === "\\") i++;
      else if (c === quote) quote = null;
    } else if (c === '"' || c === "'") quote = c;
    else if (c === "[" || c === "(" || c === "{") depth++;
    else if (c === "]" || c === ")" || c === "}") depth--;
    else if (c === "," && depth === 0) {
      out.push(s.slice(start, i));
      start = i + 1;
    }
  }
  out.push(s.slice(start));
  return out.filter((x) => x.trim() !== "");
}

/** The smallest single change turning `a` into `b`, so the cursor and scroll position survive. */
export function diffRange(a: string, b: string): { from: number; to: number; insert: string } {
  let start = 0;
  const max = Math.min(a.length, b.length);
  while (start < max && a.charCodeAt(start) === b.charCodeAt(start)) start++;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a.charCodeAt(endA - 1) === b.charCodeAt(endB - 1)) {
    endA--;
    endB--;
  }
  return { from: start, to: endA, insert: b.slice(start, endB) };
}
