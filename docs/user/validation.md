# Validation

Sommerfeld's numbers come from the NEC-2 engine (nec2c), and the validation suite checks them against published reference values. Each case is a design in [`validation/`](../../validation); its `[[goal]]`s state the reference values and tolerances, and its description cites the source. Run it with:

```
sommerfeld validate            # all cases
sommerfeld validate --case dipole-half-wave
```

A case passes when, on nec2c:
- every reference goal is met;
- the energy balance holds (input power = radiated + losses, within 1%) wherever it applies;
- the Average Gain Test passes (0 ± 0.1 dB, lossless free-space cases);
- the result is converged (re-solving on a twice-as-dense mesh changes Z by under 2% and peak gain by under 0.2 dB);

and **necpp**, an independent C++ implementation of NEC-2, agrees with nec2c within 0.5% in impedance and 0.05 dB in peak gain. CI runs the suite on Linux, macOS and Windows.

## Cases

| Case | Reference | Result (nec2c, Windows) |
|---|---|---|
| `dipole-half-wave` | Thin half-wave dipole: Z = 73.1 + j42.5 Ω (limit for vanishing radius), gain 2.15 dBi | Z = 77.7 + j44.2 Ω at radius 1e-5 λ, gain 2.16 dBi |
| `monopole-quarter-wave` | Quarter-wave monopole on perfect ground: 36.5 + j21.3 Ω, 5.16 dBi | 38.9 + j22.3 Ω, 5.17 dBi |
| `dipole-short` | Short dipole: R = 20π²(L/λ)² = 1.974 Ω at L = 0.1 λ, 1.76 dBi | R = 2.022 Ω, 1.77 dBi |
| `loop-small` | Small loop: R = 20π²(C/λ)⁴ = 1.234 mΩ at C = 0.05 λ, 1.76 dBi | R = 1.251 mΩ, 1.75 dBi |
| `dipole-real-ground` | Cross-check only: dipole 0.15 λ over average ground, Sommerfeld model | nec2c and necpp agree within 0.04% |

Every case also passes the energy balance (within 0.2%), the Average Gain Test where it applies (within 0.02 dB), convergence, and the necpp cross-check (within 0.04%).

## What the suite found

- **Finite wire radius.** The textbook 73.1 + j42.5 Ω is the limit for an infinitely thin dipole. A real wire has a higher resistance: NEC-2 gives 87.7, 79.7 and 77.7 Ω for radii of 1e-3, 1e-4 and 1e-5 wavelengths. The dipole and monopole cases therefore check R against a band that this limit bounds from below.
- **Short dipoles.** When the impedance is almost all reactance (about −j2800 Ω for a 0.1 λ dipole), NEC-2's resistance drifts slowly as the segmentation changes, while |Z| converges. A 0.02 λ dipole is not a usable reference at all.
- **Small loops.** The 20π²(C/λ)⁴ formula assumes a perfectly uniform current. A loop fed at one point also carries a small electric-dipole current, which radiates much more strongly, so at C = 0.1 λ NEC-2 gives R about 11% above the formula, whatever the wire radius. At C = 0.05 λ it agrees within 1.4%.
- **The specification's example ground plane fails the Average Gain Test.** The 915 MHz ground plane with drooping radials has an average gain of +0.37 dB: by NEC-2's own averaging (RP with averaging enabled) as well as Sommerfeld's. The model, not the solver, is at fault: five wires meet at the feed. `sommerfeld check --goals` reports it as an error, which is the purpose of the test.

## Still to add

- Dipole over real ground against published NEC-2 height curves.
- Published designs (3-element Yagi, Moxon, quadrifilar helix).

## Import round trip

`.nec` import is tested separately: every example deck shipped with nec2c, plus Sommerfeld's own decks using 4nec2 `SY` symbols, moves and copies (`tests/corpus/`), is imported, solved through Sommerfeld, and compared with stock nec2c on the original deck. 76 decks give the same port impedance within the 5 printed digits. The others use features the importer rejects with a message: surface patches, plane-wave or current sources, tapered wires, a second ground medium, transmission-line shunt admittances, or conductivity on part of a wire.
