# Solving and exporting

`sommerfeld solve`, `deck`, `export` and `check --goals` run the design's checks first and refuse to continue if there are errors (see [checks.md](checks.md)). Warnings are printed to stderr; results go to stdout or files.

All three use one analysis: the one named with `--analysis <id>`, or else the first `sweep` in the file.

## `sommerfeld solve design.sfd`

Solves every frequency of the sweep with the bundled NEC-2 engine (nec2c) and prints impedance, SWR and return loss at each port:

```
     frequency             port1 Z (ohm)      SWR   RL (dB)
       902 MHz          64.247 + j38.087     2.02      9.43
```

| Option | Effect |
|---|---|
| `--json` | The full results as JSON (below) |
| `--format csv` | The sweep table as CSV |
| `--out <dir>` | Write `results.json` (or `results.csv` with `--format csv`) into the directory |
| `--no-cache` | Don't read or write the results cache |
| `--workers <n>` | Number of nec2c processes (default: the number of CPUs, at most 8) |

SWR and return loss are relative to each port's `z0` (the design's `z0` unless the source sets its own).

## `sommerfeld deck design.sfd [-o file.nec]`

Writes the NEC-2 card deck for the analysis. It runs unchanged in stock nec2c (or any NEC-2), which makes it useful for bug reports and for comparing with other tools. `CM` lines record the design, the analysis and which NEC tag is which wire. Coordinates are in metres and frequencies in MHz. Arcs and helices appear as their straight segments (one `GW` card per segment, sharing the element's tag).

## `sommerfeld export design.sfd ...`

| Option | Writes |
|---|---|
| `--touchstone file.sNp` | S-parameters, Touchstone 1.1, real/imaginary, Hz |
| `--csv file.csv` | The sweep table: per port `z_re`, `z_im`, `gamma_re`, `gamma_im`, `swr`, `return_loss_db` |
| `--currents-csv file.csv` | The current at every segment centre, per frequency |
| `--far-field-csv file.csv` | The raw far field (r E_theta, r E_phi in volts, for the design's own excitation) |
| `--nec file.nec` | The NEC-2 deck (as `sommerfeld deck`) |
| `--json file.json` | The same document as `solve --json` |

Several can be given at once. For an N-port design, the S-parameters come from N solves, each driving one port at 1 V with the other sources shorted. Touchstone 1.1 allows one reference impedance, so every port must have the same `z0`.

Gain, directivity and other pattern figures are not computed yet (milestone M3); the far-field CSV holds the raw fields they will be computed from.

## `sommerfeld check --goals design.sfd`

Checks the design, solves each analysis that has `[[goal]]`s (or the first sweep), and reports:

- each goal, pass or fail, with the worst frequency;
- the **energy balance** and the **Average Gain Test** at the centre frequency (solved with a full-sphere far field);
- the **convergence check**: the band edges and centre re-solved on a twice-as-dense mesh.

A failed goal, energy balance or Average Gain Test is an error, so `check --goals` exits with status 1; that makes it an antenna regression test for CI. Not being converged is a warning. See [checks.md](checks.md#after-solving-goals-and-trust-checks) and `--json` for the full results.

## `sommerfeld convert old.nec -o new.sfd`

Imports a NEC-2 deck. 4nec2 `SY` symbols become `[params]` and fields that use them stay symbolic. `GW` and `GA` become wires and arcs with the deck's segment counts; `GH` helices, and anything moved or copied by `GM`, `GR` or `GX`, become explicit straight wires (exactly the deck's geometry). `GS` becomes the design's `units` when it scales by a unit such as mm. Ground, voltage sources, loads (types 0, 1, 4, 5), transmission lines, linear frequency sweeps and radiation patterns are translated; `CM` comments become the description. Cards that only affect printing or solver options are dropped with a warning, and anything that can't be represented (patches, non-voltage sources, tapered wires, ...) is an error naming the line.

## `sommerfeld validate`

Runs the validation suite in `validation/` on nec2c and, if it is built (`scripts/build-necpp.sh`), cross-checks it on necpp. See [validation.md](validation.md).

## The results cache

Results are cached per frequency in `.sommerfeld/cache/` next to the design file. Solving the same geometry at a frequency already solved, with the same engine build, is instant: undoing a change, or re-running a sweep that overlaps an earlier one, re-uses earlier results. The folder ignores itself in git and can be deleted at any time.

## JSON (`sommerfeld.solve/1`)

```json
{
  "schema": "sommerfeld.solve/1",
  "ok": true,
  "diagnostics": [],
  "provenance": { "sommerfeld": "0.0.0", "engine": { "id": "nec2c", "version": "...", "build": "sha256:..." }, "job_hash": "..." },
  "analysis": "band",
  "solved": 27, "cached": 0,
  "frequencies": [
    {
      "frequency": 902000000.0,
      "ports": [{ "id": "port1", "voltage": [1, 0], "current": [0.0115, -0.0068], "z": [64.25, 38.09], "z0": 50, "gamma": [0.21, 0.26], "swr": 2.02, "return_loss_db": 9.43 }],
      "power": { "input": 0.0058, "structure_loss": 0.00001, "network_loss": 0 },
      "currents": [[0.0115, -0.0068]],
      "far_field": [{ "theta": 0.0, "phi": 0.0, "e_theta": [0, 0], "e_phi": [0, 0] }]
    }
  ]
}
```

Complex numbers are `[real, imaginary]`. All values are SI: hertz, volts, amps, ohms, watts, radians. `currents` and `far_field` appear only when the analysis asks for them (`outputs = ["impedance", "currents", "far_field"]`). Segment currents are in mesh order (see `sommerfeld mesh --json`). `swr` is `null` for a fully reflecting port.

## Precision

nec2c's printed tables carry 5 significant digits. Sommerfeld builds nec2c with a small patch that also prints every result at full double precision, and reads those values, so results are as precise as the solver itself.
