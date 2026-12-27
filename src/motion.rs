//! The two curves of the original's movements.

/// CSS `cubic-bezier(x1, y1, x2, y2)` at `x`.
fn bezier((x1, y1, x2, y2): (f32, f32, f32, f32), x: f32) -> f32 {
    let at = |t: f32, a: f32, b: f32| 3. * (1. - t) * (1. - t) * t * a + 3. * (1. - t) * t * t * b + t * t * t;
    let (mut low, mut high) = (0., 1.);
    for _ in 0..16 {
        let middle = (low + high) / 2.;
        if at(middle, x1, x2) < x { low = middle } else { high = middle }
    }
    at(low, y1, y2)
}

/// Fast at first, then slower.
pub fn ease_out(share: f32) -> f32 {
    bezier((0.23, 1., 0.32, 1.), share.clamp(0., 1.))
}

/// Slow at both ends.
pub fn ease_in_out(share: f32) -> f32 {
    bezier((0.77, 0., 0.175, 1.), share.clamp(0., 1.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_at_zero_and_end_at_one() {
        for curve in [ease_out, ease_in_out] {
            assert!(curve(0.) < 0.001 && curve(1.) > 0.999);
        }
        assert!(ease_out(0.3) > 0.8 && ease_in_out(0.3) < 0.2);
    }
}
