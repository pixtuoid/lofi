//! A voice's setting that changes with frequency, set at a few of them.

/// A value at each of some frequencies, `(hz, value)`, `hz` rising, read
/// between them on a log frequency axis.
pub(super) type Curve = &'static [(f32, f32)];

/// `curve` at `hz`, and the nearer end's value past its ends.
pub(super) fn read(curve: Curve, hz: f32) -> f32 {
    let i = curve
        .partition_point(|&(at, _)| at < hz)
        .clamp(1, curve.len() - 1);
    let ((lo, a), (hi, b)) = (curve[i - 1], curve[i]);
    a + (b - a) * (hz.clamp(lo, hi) / lo).ln() / (hi / lo).ln()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A curve passes its points, reads halfway between two at their geometric
    /// middle, and holds its ends.
    #[test]
    fn a_curve_reads_its_points_and_between_them() {
        const CURVE: Curve = &[(100.0, -6.0), (400.0, 2.0), (1600.0, -4.0)];
        let near = |hz, want: f32| {
            let got = read(CURVE, hz);
            assert!((got - want).abs() < 1e-4, "{got} at {hz} Hz, not {want}");
        };
        near(100.0, -6.0);
        near(200.0, -2.0);
        near(400.0, 2.0);
        near(800.0, -1.0);
        near(1600.0, -4.0);
        near(50.0, -6.0);
        near(3200.0, -4.0);
    }
}
