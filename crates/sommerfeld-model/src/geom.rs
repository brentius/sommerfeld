// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! 3D vectors, rigid transforms and the wire paths (lines, arcs, helices).
//! All coordinates are in metres.

use serde::Serialize;

/// A point or vector in metres.
pub type Vec3 = [f64; 3];

/// `a + b`.
pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `a - b`.
pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `k * a`.
pub fn scale(a: Vec3, k: f64) -> Vec3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

/// The dot product.
pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The cross product.
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The Euclidean length.
pub fn norm(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

/// The distance between two points.
pub fn dist(a: Vec3, b: Vec3) -> f64 {
    norm(sub(a, b))
}

/// `a` scaled to unit length, or `None` if it is (nearly) zero.
pub fn normalize(a: Vec3) -> Option<Vec3> {
    let n = norm(a);
    if n < 1e-300 || !n.is_finite() {
        None
    } else {
        Some(scale(a, 1.0 / n))
    }
}

/// An affine map `p -> m p + t`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    /// The linear part, row-major.
    pub m: [[f64; 3]; 3],
    /// The translation.
    pub t: Vec3,
}

impl Affine {
    /// The identity.
    pub const IDENTITY: Affine = Affine {
        m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        t: [0.0; 3],
    };

    /// A translation by `offset`.
    pub fn translate(offset: Vec3) -> Self {
        Affine {
            t: offset,
            ..Self::IDENTITY
        }
    }

    /// A rotation by `angle` (radians, right-hand rule) about the unit axis
    /// `axis` through `origin`.
    pub fn rotate(axis: Vec3, angle: f64, origin: Vec3) -> Self {
        let [x, y, z] = axis;
        // Make quarter turns exact, so rotated copies land on exact coordinates.
        let snap = |v: f64| {
            for exact in [-1.0, 0.0, 1.0] {
                if (v - exact).abs() < 1e-15 {
                    return exact;
                }
            }
            v
        };
        let (s, c) = angle.sin_cos();
        let (s, c) = (snap(s), snap(c));
        let k = 1.0 - c;
        let m = [
            [c + x * x * k, x * y * k - z * s, x * z * k + y * s],
            [y * x * k + z * s, c + y * y * k, y * z * k - x * s],
            [z * x * k - y * s, z * y * k + x * s, c + z * z * k],
        ];
        Self::about(m, origin)
    }

    /// A mirror in the plane through `origin` with unit normal `normal`.
    pub fn mirror(normal: Vec3, origin: Vec3) -> Self {
        let n = normal;
        let mut m = [[0.0; 3]; 3];
        for (i, row) in m.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v = f64::from(u8::from(i == j)) - 2.0 * n[i] * n[j];
            }
        }
        Self::about(m, origin)
    }

    fn about(m: [[f64; 3]; 3], origin: Vec3) -> Self {
        let a = Affine { m, t: [0.0; 3] };
        // p -> m (p - o) + o
        let t = sub(origin, a.vector(origin));
        Affine { m, t }
    }

    /// Apply to a vector (the linear part only).
    pub fn vector(&self, v: Vec3) -> Vec3 {
        let m = &self.m;
        [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
    }

    /// Apply to a point.
    pub fn point(&self, p: Vec3) -> Vec3 {
        add(self.vector(p), self.t)
    }
}

/// The shape of one wire element, in absolute coordinates.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Path {
    /// A straight wire.
    Line {
        /// First end.
        start: Vec3,
        /// Second end.
        end: Vec3,
    },
    /// A circular arc: `center + radius (cos a u + sin a v)` for `a` from
    /// `start_angle` to `end_angle` (radians). `u` and `v` are orthonormal.
    Arc {
        /// Centre of the circle.
        center: Vec3,
        /// Radius of the circle (not of the wire).
        radius: f64,
        /// Unit vector at angle 0.
        u: Vec3,
        /// Unit vector at angle 90 degrees.
        v: Vec3,
        /// Starting angle.
        start_angle: f64,
        /// End angle.
        end_angle: f64,
    },
    /// A helix: at `t` from 0 to `turns`, the point is
    /// `base + r (cos 2 pi t u + sin 2 pi t v) + t pitch axis`, with `r` going
    /// linearly from `radius_start` to `radius_end`. The winding sense is in
    /// `v` (for a right-handed helix `v = axis x u`).
    Helix {
        /// Centre of the first turn's start.
        base: Vec3,
        /// Unit axis direction.
        axis: Vec3,
        /// Unit vector from the axis to the start point.
        u: Vec3,
        /// Unit vector a quarter turn on.
        v: Vec3,
        /// Number of turns.
        turns: f64,
        /// Axial advance per turn.
        pitch: f64,
        /// Helix radius at the start.
        radius_start: f64,
        /// Helix radius at the end.
        radius_end: f64,
    },
}

impl Path {
    /// The point at parameter `s` in `[0, 1]`.
    pub fn point(&self, s: f64) -> Vec3 {
        match *self {
            Path::Line { start, end } => add(start, scale(sub(end, start), s)),
            Path::Arc {
                center,
                radius,
                u,
                v,
                start_angle,
                end_angle,
            } => {
                let a = start_angle + (end_angle - start_angle) * s;
                add(
                    center,
                    add(scale(u, radius * a.cos()), scale(v, radius * a.sin())),
                )
            }
            Path::Helix {
                base,
                axis,
                u,
                v,
                turns,
                pitch,
                radius_start,
                radius_end,
            } => {
                let t = turns * s;
                let a = std::f64::consts::TAU * t;
                let r = radius_start + (radius_end - radius_start) * s;
                add(
                    add(base, scale(axis, t * pitch)),
                    add(scale(u, r * a.cos()), scale(v, r * a.sin())),
                )
            }
        }
    }

    /// The two end points.
    pub fn ends(&self) -> [Vec3; 2] {
        [self.point(0.0), self.point(1.0)]
    }

    /// The length along the path (for helices, a fine chord approximation).
    pub fn length(&self) -> f64 {
        match *self {
            Path::Line { start, end } => dist(start, end),
            Path::Arc {
                radius,
                start_angle,
                end_angle,
                ..
            } => radius * (end_angle - start_angle).abs(),
            Path::Helix { turns, .. } => {
                let n = ((turns.abs() * 128.0).ceil() as usize).clamp(128, 100_000);
                (0..n)
                    .map(|i| {
                        dist(
                            self.point(i as f64 / n as f64),
                            self.point((i + 1) as f64 / n as f64),
                        )
                    })
                    .sum()
            }
        }
    }

    /// Whether this is a straight line.
    pub fn is_line(&self) -> bool {
        matches!(self, Path::Line { .. })
    }

    /// This path moved by `a`.
    pub fn transformed(&self, a: &Affine) -> Path {
        match *self {
            Path::Line { start, end } => Path::Line {
                start: a.point(start),
                end: a.point(end),
            },
            Path::Arc {
                center,
                radius,
                u,
                v,
                start_angle,
                end_angle,
            } => Path::Arc {
                center: a.point(center),
                radius,
                u: a.vector(u),
                v: a.vector(v),
                start_angle,
                end_angle,
            },
            Path::Helix {
                base,
                axis,
                u,
                v,
                turns,
                pitch,
                radius_start,
                radius_end,
            } => Path::Helix {
                base: a.point(base),
                axis: a.vector(axis),
                u: a.vector(u),
                v: a.vector(v),
                turns,
                pitch,
                radius_start,
                radius_end,
            },
        }
    }
}

/// A unit vector perpendicular to the unit vector `axis`. For the coordinate
/// axes it is the next axis in x, y, z order (x for z, as NEC's GH card uses).
pub fn perpendicular(axis: Vec3) -> Vec3 {
    let candidates = [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]];
    // Pick the coordinate axis least aligned with `axis`, preferring the
    // "next" one: for x -> y, for y -> z, for z -> x.
    let ix = (0..3)
        .max_by(|&i, &j| axis[i].abs().total_cmp(&axis[j].abs()))
        .unwrap_or(2);
    let e = candidates[ix];
    let p = sub(e, scale(axis, dot(e, axis)));
    normalize(p).unwrap_or([1.0, 0.0, 0.0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn close(a: Vec3, b: Vec3) -> bool {
        dist(a, b) < 1e-12
    }

    #[test]
    fn rotation_follows_the_right_hand_rule() {
        let r = Affine::rotate([0.0, 0.0, 1.0], FRAC_PI_2, [0.0; 3]);
        assert!(close(r.point([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]));
        let r = Affine::rotate([0.0, 0.0, 1.0], PI, [1.0, 0.0, 0.0]);
        assert!(close(r.point([2.0, 0.0, 5.0]), [0.0, 0.0, 5.0]));
    }

    #[test]
    fn mirror_reflects_through_the_plane() {
        let m = Affine::mirror([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert!(close(m.point([3.0, 2.0, 1.0]), [-1.0, 2.0, 1.0]));
    }

    #[test]
    fn arc_and_helix_lengths() {
        let arc = Path::Arc {
            center: [0.0; 3],
            radius: 2.0,
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
            start_angle: 0.0,
            end_angle: PI,
        };
        assert!((arc.length() - 2.0 * PI).abs() < 1e-12);
        assert!(close(arc.point(1.0), [-2.0, 0.0, 0.0]));
        let helix = Path::Helix {
            base: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 1.0, 0.0],
            turns: 3.0,
            pitch: 0.1,
            radius_start: 0.05,
            radius_end: 0.05,
        };
        let exact = 3.0 * ((2.0 * PI * 0.05f64).powi(2) + 0.01).sqrt();
        assert!((helix.length() - exact).abs() / exact < 1e-4);
        assert!(close(helix.point(1.0), [0.05, 0.0, 0.3]));
    }

    #[test]
    fn perpendicular_is_perpendicular() {
        assert!(close(perpendicular([0.0, 0.0, 1.0]), [1.0, 0.0, 0.0]));
        let a = normalize([1.0, 2.0, 3.0]).unwrap();
        assert!(dot(perpendicular(a), a).abs() < 1e-12);
    }
}
