// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Diagnostics: errors, warnings and notes with a source span, a stable code
//! and a "why?" explanation (spec section 6.1).
//!
//! Codes are part of the CLI's JSON output, so scripts may depend on them.
//! Every code is listed in [`CODES`] and documented in `docs/user/checks.md`.

use serde::Serialize;

use crate::span::Span;

/// How serious a diagnostic is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// The design can't be solved, or the result would be wrong.
    Error,
    /// The result is likely to be inaccurate.
    Warning,
    /// Worth knowing; not a problem by itself.
    Info,
}

impl Severity {
    /// The lower-case name used in output (`error`, `warning`, `info`).
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
}

/// One finding about a design.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Diagnostic {
    /// Error, warning or info.
    pub severity: Severity,
    /// Stable identifier, for example `segment-too-long`. See [`CODES`].
    pub code: &'static str,
    /// What is wrong, in one sentence.
    pub message: String,
    /// Where in the file, if known.
    pub span: Option<Span>,
    /// How to fix it, if there's a specific suggestion.
    pub help: Option<String>,
}

impl Diagnostic {
    fn new(severity: Severity, code: &'static str, message: impl Into<String>) -> Self {
        debug_assert!(why(code).is_some(), "undocumented diagnostic code {code}");
        Diagnostic {
            severity,
            code,
            message: message.into(),
            span: None,
            help: None,
        }
    }

    /// A new error.
    pub fn error(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Severity::Error, code, message)
    }

    /// A new warning.
    pub fn warning(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Severity::Warning, code, message)
    }

    /// A new info note.
    pub fn info(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Severity::Info, code, message)
    }

    /// Attach a source span.
    pub fn at(mut self, span: impl Into<Option<Span>>) -> Self {
        self.span = span.into();
        self
    }

    /// Attach a fix suggestion.
    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// The "why?" explanation for this diagnostic's code.
    pub fn why(&self) -> &'static str {
        why(self.code).unwrap_or("")
    }

    /// The documentation anchor for this diagnostic's code.
    pub fn docs(&self) -> String {
        format!("docs/user/checks.md#{}", self.code)
    }
}

/// Whether any diagnostic in the list is an error.
pub fn has_errors(diags: &[Diagnostic]) -> bool {
    diags.iter().any(|d| d.severity == Severity::Error)
}

/// Every diagnostic code with its "why?" explanation.
pub const CODES: &[(&str, &str)] = &[
    // Reading the file.
    (
        "toml-syntax",
        "The file is not valid TOML, so nothing else in it can be read.",
    ),
    (
        "non-ascii",
        "Everything with meaning in a design file is printable ASCII, so it can be typed on any keyboard. Only name, description, doc and comments may hold other characters.",
    ),
    (
        "format-version",
        "The `sommerfeld` key says which version of the format the file uses, so older and newer readers can tell whether they understand it.",
    ),
    (
        "unknown-key",
        "A key the format doesn't define is usually a typo, and silently ignoring it would change the design without telling you.",
    ),
    (
        "missing-key",
        "This value is required; there is no safe default for it.",
    ),
    (
        "wrong-type",
        "The value has the wrong TOML type for this key (for example a number where a list is expected).",
    ),
    (
        "invalid-value",
        "The value is outside what this key allows.",
    ),
    (
        "invalid-id",
        "Ids and names are referenced from other parts of the file, so they must be simple ASCII identifiers that can't be confused with units or built-in names.",
    ),
    (
        "duplicate-id",
        "Two things share an id, so references to it would be ambiguous.",
    ),
    (
        "unknown-reference",
        "The file refers to a parameter, point, wire, port or analysis that doesn't exist.",
    ),
    // Expressions.
    (
        "expression-syntax",
        "The expression can't be parsed. Expressions use numbers with optional units, + - * / ^, parentheses, parameter names, @point.x/y/z and built-in functions.",
    ),
    (
        "unknown-name",
        "The expression uses a name that is not a parameter, a built-in constant or a built-in function.",
    ),
    (
        "dimension-mismatch",
        "Every value carries physical dimensions, and adding or comparing values of different dimensions (a length and a frequency, say) is meaningless.",
    ),
    (
        "math-error",
        "The expression has no finite value here (for example a division by zero or the square root of a negative number).",
    ),
    (
        "dependency-cycle",
        "Parameters and points are evaluated in dependency order, which is impossible when they depend on each other in a loop.",
    ),
    (
        "param-out-of-range",
        "A parameter's value is outside its own min/max range, which is also the slider range and the optimizer's bounds.",
    ),
    (
        "not-checked-yet",
        "This part of the format is read but not fully checked by this version of Sommerfeld, because the feature that uses it isn't built yet.",
    ),
    // Meshing and model checks (spec sections 5 and 6.1).
    (
        "zero-length",
        "A wire with no length has no segments and can't carry current.",
    ),
    (
        "segment-too-long",
        "Method-of-moments assumes the current changes little along each segment. Segments longer than 0.1 wavelength (at the highest frequency) give wrong results; above 0.05 wavelength accuracy suffers.",
    ),
    (
        "segment-too-short",
        "Segments shorter than about 0.001 wavelength lose numerical precision in NEC-2.",
    ),
    (
        "thin-wire",
        "NEC-2's thin-wire kernel assumes segments much longer than the wire radius (length/radius of at least 8, never below 2) and wires much thinner than a wavelength (2*pi*radius/wavelength under 0.1).",
    ),
    (
        "junction-step",
        "Where wires join, a sudden change in segment length (a ratio above 5) makes the current at the junction inaccurate.",
    ),
    (
        "junction-radius",
        "Joining wires of different radius is allowed, but large radius steps reduce accuracy at the junction.",
    ),
    (
        "near-miss",
        "These wire ends are very close but don't touch, so they are not connected. This is usually a junction that was meant to join; use a shared named point to make it exact.",
    ),
    (
        "intersecting-wires",
        "Wires that cross or touch without a junction aren't connected electrically, and closer than their radii the thin-wire model is invalid. NEC-2 only connects wires at segment ends.",
    ),
    (
        "overlapping-wires",
        "Two wires occupy the same space, which the thin-wire model can't represent.",
    ),
    (
        "close-parallel",
        "Parallel wires only a few radii apart, or close parallel wires whose segments don't line up, are modelled inaccurately by NEC-2.",
    ),
    (
        "near-ground",
        "The ground model loses accuracy for wires very close to real ground: the Sommerfeld model below about 0.001 wavelength, and the reflection-coefficient approximation below about 0.1 wavelength.",
    ),
    (
        "below-ground",
        "Wires below a perfect ground are inside a perfect conductor and can't be modelled.",
    ),
    (
        "unsupported-feature",
        "The design uses a feature that the format reserves but the current engine can't solve.",
    ),
    (
        "source-placement",
        "A source's segment should be about as long as its neighbours, and a centre source needs an odd number of segments to be exactly centred.",
    ),
    // Goals and trust checks after a solve (spec sections 6.2 and 6.3).
    (
        "goal-failed",
        "A [[goal]] is not met by the solved design. This is what makes `sommerfeld check --goals` usable as an antenna regression test in CI.",
    ),
    (
        "energy-balance",
        "The power the sources deliver should equal the radiated power (integrated over the far field) plus losses, within 1%. A larger error means the solution can't be trusted.",
    ),
    (
        "average-gain",
        "For a lossless antenna in free space the gain averaged over the whole sphere is exactly 1 (0 dB). NEC users call this the Average Gain Test; more than 0.1 dB off means the model is numerically unsound.",
    ),
    (
        "not-converged",
        "Results that change noticeably when the mesh is made twice as dense (more than 2% in impedance or 0.2 dB in peak gain) depend on the segmentation, so they aren't converged.",
    ),
    ("solve-failed", "The engine couldn't solve the design."),
    (
        "bad-placement",
        "A source or load is placed outside the wire it is on.",
    ),
];

/// The "why?" explanation for `code`, or `None` if the code is unknown.
pub fn why(code: &str) -> Option<&'static str> {
    CODES.iter().find(|(c, _)| *c == code).map(|(_, w)| *w)
}

/// The closest of `candidates` to `word`, if it's within a small edit distance.
pub fn suggest<'a>(word: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    if word.len() < 2 {
        return None;
    }
    let limit = if word.len() <= 3 { 1 } else { 2 };
    candidates
        .into_iter()
        .map(|c| (edit_distance(word, c), c))
        .filter(|(d, _)| *d <= limit)
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            cur.push((prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_and_kebab_case() {
        let mut seen = std::collections::HashSet::new();
        for (code, why) in CODES {
            assert!(seen.insert(code), "duplicate code {code}");
            assert!(
                code.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "{code}"
            );
            assert!(!why.is_empty());
        }
    }

    #[test]
    fn suggests_close_words() {
        assert_eq!(suggest("raduis", ["radius", "from", "to"]), Some("radius"));
        assert_eq!(suggest("xyz", ["radius", "from"]), None);
    }
}
