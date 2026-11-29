# Diagnostics and model checks

`sommerfeld check design.sfd` reads a design, resolves it, segments it and runs the model checks. Every finding has a **severity**, a **code**, a position in the file and an explanation. The codes are stable: scripts and CI may match on them (`sommerfeld check --json`).

- **error**: the design can't be solved, or the result would be wrong. `check` exits with status 1.
- **warning**: the result is likely to be inaccurate.
- **info**: worth knowing; not a problem by itself.

"Wavelength" in the model checks means the wavelength at the **highest frequency** any analysis uses (the design frequency if there are no sweeps), because that is where segments are electrically longest.

The thresholds below are Sommerfeld's defaults. They follow the usual NEC-2 modelling guidelines; where a guideline gives no exact number, the value chosen is marked *(default chosen by Sommerfeld)*.

## Reading the file

### `toml-syntax`
The file is not valid TOML, so nothing else in it can be read. The message comes from the TOML parser and points at the problem.

### `non-ascii`
Everything with meaning in a design file (keys, ids, expressions, units, built-in names, enum values) must be printable ASCII, so it can be typed on any keyboard. Write `lambda`, not λ; `deg`, not °; `ohm`, not Ω; `um`, not µm. Only `name`, `description`, `doc` and comments may hold other characters. The message suggests the ASCII spelling.

### `format-version`
The file must start with `sommerfeld = "0.1"`. A newer **major** version is an error (update Sommerfeld); a newer **minor** version is a warning, because the file may use keys this version doesn't know.

### `unknown-key`
A key the format doesn't define. It is usually a typo, and ignoring it would silently change the design, so it is an error. The message suggests the closest valid key.

### `missing-key`
A required value is missing (for example a wire's `radius`, or the design `frequency`).

### `wrong-type`
The value has the wrong TOML type, for example a single table `[wire]` where a list of tables `[[wire]]` is expected, or a number where a list is expected.

### `invalid-value`
The value is outside what the key allows: a negative length, a fraction outside 0 to 1, an unknown material or ground preset, a sweep whose `to` is below its `from`, and so on.

### `invalid-id`
Ids and names must start with a letter or `_`, followed by letters, digits or `_` (element ids may also use `-`). Parameter and point names can't be a built-in constant (`pi`, `c`, `lambda`, `f0`), a function name or a unit (`mm`, `deg`, ...). The `#` character is reserved for the ids of copies (`radial#2`).

### `duplicate-id`
Two things of the same kind share an id, so references to it would be ambiguous. Wires, arcs and helices share one set of ids.

### `unknown-reference`
The file refers to a parameter, point (`@name`), wire, source or analysis that doesn't exist. The message suggests the closest existing name.

## Expressions

### `expression-syntax`
The expression can't be parsed. Expressions use numbers with optional units (`3 mm`, `14.2 MHz`), `+ - * / ^`, parentheses, parameter names, point coordinates (`@tip.z`), the constants `pi`, `c`, `lambda`, `f0` and the built-in functions. A unit must follow its number directly: `2*h + 1 mm`, not `2*h mm`.

### `unknown-name`
The expression uses a name that is not a parameter, a built-in constant or a built-in function. `lambda` and `f0` also need `[design] frequency`.

### `dimension-mismatch`
Every value carries physical dimensions. Adding a length to a frequency, taking the sine of a length, or giving a wire a radius of `1 MHz` is an error, and the message names both dimensions. Plain numbers are treated as lengths in the design's default `units` where a length is expected; angles, frequencies and impedances always need a unit.

### `math-error`
The expression has no finite value: a division by zero, the square root of a negative number, `asin` of a value above 1, or a wire gauge outside the table.

### `dependency-cycle`
Parameters and points are evaluated in dependency order. If they depend on each other in a loop, the message shows the whole loop (`a -> b -> e -> a`).

### `param-out-of-range` (warning)
A parameter's value lies outside its own `min` and `max`, which are also the slider range and the optimizer's bounds.

### `not-checked-yet`
This part of the file is read but not fully checked yet, because the feature that uses it isn't built: `param_sweep` and `optimize` analyses (v0.2), `convergence` analyses (M3), and goal metrics outside the known list.

## Meshing and model checks

### `zero-length`
A wire whose ends coincide has no segments and can't carry current.

### `segment-too-long`
Method-of-moments assumes the current changes little along each segment. A segment longer than **0.1 wavelength** is an error; longer than **0.05 wavelength** is a warning. Use a finer `[mesh] density` or more `segments`.

### `segment-too-short`
A segment shorter than **0.001 wavelength** is a warning: NEC-2 loses numerical precision.

### `thin-wire`
NEC-2's thin-wire kernel assumes each segment is much longer than the wire radius. Segment length / radius below **2** is an error; below **8** is a warning. A wire whose circumference is more than 0.1 wavelength (2 pi radius / wavelength > 0.1) is also flagged as a warning.

### `junction-step` (warning)
Where wires join, adjacent segment lengths should not change by more than a factor of **5**. Automatic segmentation adjusts segment counts to keep within this; the warning appears when fixed `segments` prevent it.

### `junction-radius`
Wires of different radius joined at a junction: info, or a warning if the radius ratio is above **10** *(default chosen by Sommerfeld)*.

### `near-miss` (warning)
Two wire ends are closer than **0.01 wavelength** but further apart than the junction tolerance (**1e-6 wavelength**), so they are not connected. This is usually a junction that was meant to join. Make the wires share a named point (`from = "@feed"`), which makes the join exact.

### `intersecting-wires` (error)
Two wires cross or touch (closer than the sum of their radii) without a junction, or a wire ends part-way along another. NEC-2 only connects wires at segment ends, so they are not electrically connected, and the thin-wire model is invalid where they touch. Split the wire at the crossing with a shared named point.

### `overlapping-wires` (error)
Two wires lie along each other, occupying the same space.

### `close-parallel` (warning)
Parallel wires closer than **4 wire radii** *(default chosen by Sommerfeld)*, or parallel wires closer than their segment length whose segments don't line up. NEC-2 models both inaccurately. Automatic segmentation lines up parallel wires of equal length that are within 0.1 wavelength.

### `near-ground` (warning)
Over real ground, a segment centre closer to the ground than **0.001 wavelength** with the Sommerfeld model, or **0.1 wavelength** with the reflection-coefficient approximation, where that approximation is inaccurate.

### `below-ground` (error)
Wires below a perfect ground are inside a perfect conductor.

### `unsupported-feature` (error)
The design uses a reserved feature the current engine can't solve: `[[surface]]`, `[[dielectric]]`, wire `insulation`, transmission-line `loss`, or wires below real ground (buried radials). The format accepts these so files written now keep working; NEC-2 can't model them.

### `source-placement` (warning)
A source's segment differs in length from a neighbouring segment by more than a factor of **2** *(default chosen by Sommerfeld)*, or a centre source sits on a wire with an even number of fixed segments, so it can't be exactly centred.

### `bad-placement` (error)
A source or load is placed beyond the end of its wire (for example `at = "500 mm"` on a 300 mm wire).

## After solving: goals and trust checks

`sommerfeld check --goals design.sfd` also solves the design and reports the following. It solves each analysis that has goals, or the first sweep if there are none.

### `goal-failed` (error)
A `[[goal]]` is not met. With the default `reduce = "worst"`, every frequency in the goal's band must meet it, and the message names the worst frequency. With `reduce = "mean"`, the mean over the band is compared. This makes `sommerfeld check --goals` an antenna regression test for CI.

### `energy-balance` (error)
At the centre frequency, the far field is integrated over the full sphere (or the upper hemisphere over a perfect ground). That radiated power plus the structure and network losses must equal the input power within **1%**. Over real ground the ground absorbs power the budget can't account for, so this check is skipped.

### `average-gain` (error)
The Average Gain Test: for a lossless antenna in free space, the gain averaged over the sphere must be **0 dB within 0.1 dB**. A larger error means the model is numerically unsound, often from segmentation or wire-radius problems.

### `not-converged` (warning)
The design is re-solved at the band edges and centre on a mesh **twice as dense** (or the `factor` of a `kind = "convergence"` analysis). If the impedance changes by more than **2%**, or the peak gain by more than **0.2 dB**, the results depend on the segmentation. Use a finer `[mesh] density`.

### `solve-failed` (error)
The engine couldn't solve the design; the message includes the engine's own explanation.
