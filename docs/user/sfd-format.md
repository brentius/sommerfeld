# The `.sfd` design format (version 0.1)

A Sommerfeld design is a [TOML](https://toml.io) file with the extension `.sfd`. This page describes what Sommerfeld 0.1 reads. `sommerfeld check design.sfd` reports anything it doesn't accept, with the line and a suggested fix; the codes are listed in [checks.md](checks.md).

The format is still pre-release (0.1) and may change before v0.1.0 ships; any change gets a new format version and a migration.

## General rules

- **ASCII only** for everything with meaning: keys, ids, expressions, units, built-in names and enum values. Write `lambda`, `deg`, `ohm`, `um`. Only `name`, `description`, `doc` and comments may contain other characters.
- **Unknown keys are errors**, because a typo silently ignored would change the design.
- **Values with units are strings**: `"3 mm"`, `"915 MHz"`, `"45 deg"`. A bare number (`3`, or an expression with no unit such as `"2*3"`) is a length in the design's default `units` where a length is expected. Angles, frequencies and impedances always need a unit.
- **Ids** start with a letter or `_`, then letters, digits or `_` (element ids may also use `-`). `#` is reserved for copies.

## Expressions

Anywhere a number is expected, you may write an expression string:

- numbers with an optional unit directly after them: `14.2 MHz`, `3mm`, `1e-3 m`
- `+ - * / ^`, parentheses and unary minus; `^` binds tightest and is right-associative, so `-2^2` is `-4`
- parameter names from `[params]`
- point coordinates: `@tip.x`, `@tip.y`, `@tip.z`
- constants: `pi`, `c` (speed of light), `lambda` (wavelength at the design frequency), `f0` (the design frequency)
- functions: `sin cos tan` (of an angle, or a plain number in radians), `asin acos atan atan2` (giving an angle), `sqrt abs min max floor ceil round`, `deg(x)` and `rad(x)` (a plain number as an angle), `awg(n)` and `swg(n)` (the **radius** of that wire gauge)

Units: length `m cm mm um in ft`; frequency `Hz kHz MHz GHz`; angle `deg rad`; impedance `ohm kohm`; inductance `H mH uH nH`; capacitance `F uF nF pF`; conductivity `S/m`.

Every value carries its dimension, so `"0.25*lambda + 3 MHz"` is an error. Evaluation is exact and repeatable: no randomness and no I/O.

## Tables

### `sommerfeld` (required)
The format version: `sommerfeld = "0.1"`. A newer major version is rejected; a newer minor version gives a warning.

### `[design]` (required)
| Key | Meaning | Default |
|---|---|---|
| `frequency` | Design frequency; defines `lambda` and `f0` | required |
| `units` | Default length unit for bare numbers: `m cm mm um in ft` | `"m"` |
| `z0` | Default port reference impedance | `"50 ohm"` |
| `name`, `description` | Free text | none |
| `tags` | List of strings | `[]` |

### `[params]`
Named values, as an expression or a table:

```toml
[params]
wire_r = "1 mm"
h = { value = "0.25*lambda", min = "0.20*lambda", max = "0.30*lambda", vary = true, step = "1 mm", doc = "Radiator height" }
```

`min`, `max` and `step` must have the same dimension as `value`. A value outside `min`/`max` is a warning. Parameters may use other parameters and point coordinates in any order; a dependency loop is an error. A parameter can't be named after a constant, function or unit.

### `[points]`
Named points as `[x, y, z]`, referenced as `"@name"`:

```toml
[points]
feed = [0, 0, 0]
tip  = [0, 0, "h"]
```

Wires that share a named point join exactly.

### `[[wire]]`, `[[arc]]`, `[[helix]]`
Common keys:

| Key | Meaning | Default |
|---|---|---|
| `id` | Unique among wires, arcs and helices | required |
| `radius` | Wire radius | required |
| `material` | `perfect copper silver gold aluminum aluminium brass stainless_steel`, or `{ sigma = "5.8e7 S/m" }` | `"perfect"` |
| `segments` | `"auto"` or a whole number | `"auto"` |
| `insulation` | `{ thickness = "...", eps_r = ... }` (reserved: no v0.1 engine can solve it) | none |

A **wire** goes `from` one point `to` another; each is `"@name"` or `[x, y, z]`.

An **arc** has a `center` point, a `radius_arc`, `angles = ["start", "end"]` and a `plane` (`"xy"`, `"xz"` or `"yz"`; default `"xz"`, as on NEC's GA card). Angle 0 is along the plane's first axis, and 90 degrees along its second. `["0 deg", "360 deg"]` makes a closed loop.

A **helix** has a `base` point (default the origin), an `axis` (`"x"`, `"y"`, `"z"` or a direction `[x, y, z]`; default `"z"`), `turns`, `pitch` (advance per turn), `radius_start`, `radius_end` (default `radius_start`) and `sense` (`"right"` or `"left"`; default `"right"`). For a `"z"` axis it starts at `base + (radius_start, 0, 0)`, like NEC's GH card.

### `[[transform]]`
Applied in file order to the listed `wires` (ids of wires, arcs or helices). A base id such as `"radial"` also selects the copies made from it so far (`radial#2`, ...); a copy's id selects only that copy.

| `kind` | Keys | Effect |
|---|---|---|
| `translate` | `offset`, `copy` | Move by `offset` |
| `rotate` | `axis`, `angle`, `origin`, `copy` | Rotate about `axis` through `origin` (right-hand rule) |
| `mirror` | `plane` (`xy xz yz`), `origin`, `copy` | Reflect in the plane through `origin` |
| `rotate_copy` | `axis`, `count`, `angle`, `origin` | `count` elements in total, each `angle` (default 360 deg / `count`) further on |
| `linear_copy` | `offset`, `count` | `count` elements in total, each `offset` further on |

`origin` defaults to the origin and `axis` to `"z"`. With `copy = true`, `translate`, `rotate` and `mirror` make one moved copy instead of moving the original. Copies are named `base#2`, `base#3`, ... in the order they are made.

### `[[source]]`
| Key | Meaning | Default |
|---|---|---|
| `id` | Port id | required |
| `wire` | The element it is on | required |
| `at` | `"start"`, `"end"`, `"center"`, a fraction `0` to `1`, or a distance from the start such as `"123 mm"` | required |
| `kind` | `"voltage"` | `"voltage"` |
| `z0` | Reference impedance | the design's `z0` |
| `amplitude` | Volts (a plain number) | `1` |
| `phase` | Angle | `"0 deg"` |

### `[[load]]`
`id`, `wire`, `at` (as for sources, or `"distributed"` for every segment of the wire), and `kind`:
- `series_rlc` or `parallel_rlc` with at least one of `r`, `l`, `c`;
- `impedance` with `r` and/or `x` (resistance and reactance, in ohms).

A trap is a `parallel_rlc` load.

### `[[tline]]`
`id`, `from`, `to`, `z0`, `length`, `velocity_factor` (default 1) and `crossed` (default `false`; a crossed line swaps its conductors, reversing the phase, as in log-periodic feeds). Each end is a source id (`"port1"`) or `{ wire = "...", at = ... }`. `loss` is reserved: NEC-2 transmission lines are lossless.

### `[ground]`
| Key | Meaning |
|---|---|
| `kind` | `"free_space"` (the default if there is no `[ground]`), `"perfect"` or `"real"` |
| `preset` | Typical real ground: `city very_poor poor average very_good fresh_water sea_water`; implies `kind = "real"` |
| `eps_r`, `sigma` | Relative permittivity and conductivity; override the preset's values |
| `model` | `"sommerfeld"` (the default) or `"reflection"` (faster, inaccurate near the ground) |

The ground is the plane z = 0.

### `[mesh]`
`density` is `coarse`, `standard` (the default) or `fine` (10, 20 or 40 segments per wavelength at the highest analysis frequency), or `"lambda/N"`. `overrides = { radiator = "fine" }` sets the density of single elements (a base id also covers its copies).

### `[[analysis]]`
`id` and `kind`. A `sweep` has `from`, `to`, `points`, `outputs` (from `impedance`, `currents`, `far_field`; default `["impedance"]`) and an optional `far_field = { theta_step = "5 deg", phi_step = "5 deg" }`.

A `convergence` analysis names the sweep it checks with `of`, and optionally a density `factor` (default 2; use 4 for a deep check). `sommerfeld check --goals` re-solves that sweep's band edges and centre on a mesh `factor` times denser.

`param_sweep` and `optimize` (v0.2) are accepted but their settings are not checked yet.

### `[[goal]]`
| Key | Meaning | Default |
|---|---|---|
| `analysis` | The sweep it applies to | required |
| `metric` | What is measured (below) | required |
| `port` | The source, for port metrics | the only source, if there is one |
| `op` | `<=`, `>=`, `<`, `>` or `==` | required |
| `value` | The target, in the metric's unit | required |
| `tolerance` | For `==`, the allowed difference | 1% of `value` |
| `band` | `["from", "to"]`: only these frequencies of the sweep | the whole sweep |
| `reduce` | `"worst"` (every frequency must meet the goal) or `"mean"` | `"worst"` |
| `weight` | Weight for the optimizer (v0.2) | 1 |

Metrics:

| Metric | Unit |
|---|---|
| `swr` | ratio, relative to the port's `z0` |
| `return_loss` | dB |
| `impedance_real`, `impedance_imag` | ohm |
| `gain`, `directivity` | dBi (peak) |
| `rhcp_gain`, `lhcp_gain` | dBic (peak circular components) |
| `efficiency` | ratio, 0 to 1 |
| `front_to_back` | dB (peak against the opposite azimuth at the same elevation) |
| `beamwidth`, `beamwidth_elevation` | angle: half-power width in azimuth, or in elevation, at the peak |
| `takeoff_angle` | angle: elevation of the peak above the horizon |

Pattern metrics need the far field; `check --goals` requests it automatically.

### Reserved for later engines
`[[surface]]`, `[[dielectric]]`, wire `insulation`, transmission-line `loss` and wires below real ground are accepted so files keep working, and reported as unsupported by the NEC-2 engine.
