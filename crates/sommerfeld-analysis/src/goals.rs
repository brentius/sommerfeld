// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Evaluating `[[goal]]`s against solved results (spec section 7).

use serde::Serialize;
use sommerfeld_engine::FrequencyResult;
use sommerfeld_model::model::Goal;

use crate::{metrics, pattern};

/// Metrics that need a port.
pub const PORT_METRICS: &[&str] = &["swr", "return_loss", "impedance_real", "impedance_imag"];
/// Metrics that need the far field.
pub const PATTERN_METRICS: &[&str] = &[
    "gain",
    "directivity",
    "efficiency",
    "front_to_back",
    "beamwidth",
    "beamwidth_elevation",
    "takeoff_angle",
    "rhcp_gain",
    "lhcp_gain",
];

/// Whether `metric` needs a far-field solve.
pub fn needs_far_field(metric: &str) -> bool {
    PATTERN_METRICS.contains(&metric)
}

/// The value of `metric` at one frequency. Port metrics use `port` and its
/// `z0`. Units: SWR and efficiency are plain ratios; return loss and gains
/// in dB; impedance in ohms; angles in radians.
pub fn value(
    metric: &str,
    r: &FrequencyResult,
    port: Option<(&str, f64)>,
) -> Result<Option<f64>, String> {
    if PORT_METRICS.contains(&metric) {
        let (id, z0) = port.ok_or_else(|| format!("'{metric}' needs a port"))?;
        let p = r
            .ports
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("no result for port '{id}'"))?;
        let m = metrics::port(p, z0);
        return Ok(Some(match metric {
            "swr" => m.swr,
            "return_loss" => m.return_loss_db,
            "impedance_real" => m.z.re,
            _ => m.z.im,
        }));
    }
    if !needs_far_field(metric) {
        return Err(format!(
            "'{metric}' is not a metric Sommerfeld can evaluate"
        ));
    }
    let Some(m) = pattern::metrics(r) else {
        return Err("this metric needs the far field, which wasn't computed".into());
    };
    Ok(match metric {
        "gain" => Some(m.gain_dbi),
        "directivity" => Some(m.directivity_dbi),
        "efficiency" => Some(m.efficiency),
        "front_to_back" => m.front_to_back_db,
        "beamwidth" => m.beamwidth_azimuth,
        "beamwidth_elevation" => m.beamwidth_elevation,
        "takeoff_angle" => Some(m.takeoff_angle),
        "rhcp_gain" => Some(m.rhcp_gain_dbi),
        _ => Some(m.lhcp_gain_dbi),
    })
}

/// The outcome of one goal.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GoalResult {
    /// The goal's analysis.
    pub analysis: String,
    /// The metric.
    pub metric: String,
    /// The port, if any.
    pub port: Option<String>,
    /// The comparison.
    pub op: String,
    /// The target (SI).
    pub target: f64,
    /// The reduced value over the band that was compared (SI).
    pub value: Option<f64>,
    /// The frequency of the worst value (for `worst`), Hz.
    pub worst_frequency: Option<f64>,
    /// Whether the goal is met.
    pub passed: bool,
    /// Why it couldn't be evaluated, if so.
    pub error: Option<String>,
    /// (frequency, value) for every frequency in the band.
    pub values: Vec<(f64, Option<f64>)>,
}

fn compare(op: &str, v: f64, target: f64, tolerance: f64) -> bool {
    match op {
        "<=" => v <= target,
        ">=" => v >= target,
        "<" => v < target,
        ">" => v > target,
        _ => (v - target).abs() <= tolerance,
    }
}

/// How far `v` is from meeting the goal (larger is worse).
fn badness(op: &str, v: f64, target: f64) -> f64 {
    match op {
        "<=" | "<" => v - target,
        ">=" | ">" => target - v,
        _ => (v - target).abs(),
    }
}

/// Evaluate `goal` over `results` (one analysis), with `z0` for its port.
pub fn evaluate(goal: &Goal, results: &[FrequencyResult], z0: Option<f64>) -> GoalResult {
    let port = goal.port.as_deref().zip(z0);
    let in_band = |f: f64| {
        goal.band
            .is_none_or(|[lo, hi]| f >= lo * (1.0 - 1e-12) && f <= hi * (1.0 + 1e-12))
    };
    let mut values = Vec::new();
    let mut error = None;
    for r in results.iter().filter(|r| in_band(r.frequency)) {
        match value(&goal.metric, r, port) {
            Ok(v) => values.push((
                r.frequency,
                v.filter(|x| x.is_finite() || *x == f64::INFINITY),
            )),
            Err(e) => {
                error = Some(e);
                break;
            }
        }
    }
    let tolerance = goal.tolerance.unwrap_or(0.01 * goal.value.abs().max(1e-12));
    let mut out = GoalResult {
        analysis: goal.analysis.clone(),
        metric: goal.metric.clone(),
        port: goal.port.clone(),
        op: goal.op.clone(),
        target: goal.value,
        value: None,
        worst_frequency: None,
        passed: false,
        error,
        values: values.clone(),
    };
    if out.error.is_some() {
        return out;
    }
    if values.is_empty() {
        out.error = Some("no frequencies of the analysis are inside the goal's band".into());
        return out;
    }
    if values.iter().any(|(_, v)| v.is_none()) {
        out.error = Some(format!(
            "'{}' isn't defined at every frequency (for example, the pattern has no half-power points)",
            goal.metric
        ));
        return out;
    }
    let vals: Vec<(f64, f64)> = values
        .iter()
        .map(|(f, v)| (*f, v.expect("checked")))
        .collect();
    if goal.reduce == "mean" {
        let mean = vals.iter().map(|(_, v)| v).sum::<f64>() / vals.len() as f64;
        out.value = Some(mean);
        out.passed = compare(&goal.op, mean, goal.value, tolerance);
    } else {
        let (f, v) = vals
            .iter()
            .copied()
            .max_by(|a, b| {
                badness(&goal.op, a.1, goal.value).total_cmp(&badness(&goal.op, b.1, goal.value))
            })
            .expect("non-empty");
        out.value = Some(v);
        out.worst_frequency = Some(f);
        out.passed = vals
            .iter()
            .all(|(_, v)| compare(&goal.op, *v, goal.value, tolerance));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sommerfeld_engine::{C64, PortResult, PowerBudget};

    fn at(f: f64, z: C64) -> FrequencyResult {
        FrequencyResult {
            frequency: f,
            ports: vec![PortResult {
                id: "p".into(),
                voltage: C64::ONE,
                current: C64::ONE / z,
            }],
            currents: None,
            far_field: None,
            power: PowerBudget::default(),
        }
    }

    fn goal(metric: &str, op: &str, value: f64) -> Goal {
        Goal {
            analysis: "a".into(),
            metric: metric.into(),
            port: Some("p".into()),
            op: op.into(),
            value,
            weight: 1.0,
            band: None,
            reduce: "worst".into(),
            tolerance: None,
            span: Default::default(),
        }
    }

    #[test]
    fn worst_and_mean() {
        // SWR 1.0, 2.0 and 1.5 across three frequencies.
        let r = vec![
            at(1.0, C64::real(50.0)),
            at(2.0, C64::real(100.0)),
            at(3.0, C64::real(75.0)),
        ];
        let g = evaluate(&goal("swr", "<=", 1.8), &r, Some(50.0));
        assert!(!g.passed);
        assert_eq!(g.worst_frequency, Some(2.0));
        assert!((g.value.unwrap() - 2.0).abs() < 1e-12);
        let mut m = goal("swr", "<=", 1.8);
        m.reduce = "mean".into();
        let g = evaluate(&m, &r, Some(50.0));
        assert!(g.passed && (g.value.unwrap() - 1.5).abs() < 1e-12);
        // A band excluding the bad frequency.
        let mut b = goal("swr", "<=", 1.8);
        b.band = Some([2.5, 3.5]);
        assert!(evaluate(&b, &r, Some(50.0)).passed);
    }

    #[test]
    fn equality_uses_the_tolerance() {
        let r = vec![at(1.0, C64::new(73.0, 42.0))];
        let mut g = goal("impedance_real", "==", 73.5);
        assert!(evaluate(&g, &r, Some(50.0)).passed); // default 1%
        g.tolerance = Some(0.1);
        assert!(!evaluate(&g, &r, Some(50.0)).passed);
    }

    #[test]
    fn pattern_metrics_without_a_far_field_are_an_error() {
        let r = vec![at(1.0, C64::real(50.0))];
        let g = evaluate(&goal("gain", ">=", 2.0), &r, None);
        assert!(!g.passed && g.error.is_some());
    }
}
