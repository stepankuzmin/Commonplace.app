//! The sizes at which letters and icons are drawn.
//!
//! Drawing a letter for the first time takes far longer than showing it again. So the sizes of letters come in small
//! steps, and letters stand only on whole and half pixels of the screen, because each other place is one more picture.
//! That makes it fast enough to draw all letters in their right size in every frame of a zoom. What a frame shows
//! depends only on the place and the zoom of the canvas view, so nothing moves or changes when a zoom ends.

use super::card::EM;

/// Sizes per doubling of the zoom. The size of letters is at most 0.6% off.
const LETTER_STEPS: f32 = 64.;
/// How many sizes in each direction are drawn before a zoom needs them. A fast pinch passes about four in a frame.
const AHEAD: i32 = 8;
/// Icons are stretched to their right size, so a few sizes are enough.
const ICON_STEPS: f32 = 4.;
/// The places for a letter in the width of one pixel of the screen.
const PLACES: f32 = 2.;

/// Text smaller than this on the screen cannot be read.
const READABLE: f32 = 3.4;

/// The smallest zoom that shows letters. Below it, each line of text is a bar.
/// The number of letters on the screen grows with its area, so a large window switches to bars a little earlier.
/// That keeps the time to draw a frame about the same in every window.
pub fn readable_scale(width: f32, height: f32) -> f32 {
    (READABLE / EM).max((width * height / 26e6).sqrt())
}

/// The scale at which letters are drawn at a zoom.
pub fn letter_scale(zoom: f32) -> f32 {
    stepped(zoom, LETTER_STEPS)
}

/// The zooms around a zoom that need other letters, closest first.
pub fn neighbours(zoom: f32) -> impl Iterator<Item = f32> {
    (1..=AHEAD).flat_map(|step| [step, -step]).map(move |step| zoom * (step as f32 / LETTER_STEPS).exp2())
}

/// The scale at which icons are drawn at a zoom, before they are stretched.
pub fn icon_scale(zoom: f32) -> f32 {
    stepped(zoom, ICON_STEPS)
}

fn stepped(zoom: f32, steps: f32) -> f32 {
    ((zoom.log2() * steps).round() / steps).exp2()
}

/// The closest place for a letter. `pixels` is the number of pixels of the screen in a point.
pub fn place(x: f32, pixels: f32) -> f32 {
    let places = PLACES * pixels;
    (x * places).round() / places
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_larger_window_shows_bars_at_a_larger_zoom() {
        assert!((readable_scale(1280., 800.) - 0.243).abs() < 0.001);
        assert!((readable_scale(2560., 1440.) - 0.3766).abs() < 0.001);
    }

    #[test]
    fn letters_have_the_right_size_at_every_zoom() {
        assert_eq!(letter_scale(1.), 1.);
        for step in 0..100 {
            let zoom = 0.15 + step as f32 * 0.0235;
            assert!((letter_scale(zoom) / zoom - 1.).abs() < 0.006);
            assert!((icon_scale(zoom) / zoom - 1.).abs() < 0.1);
        }
    }

    #[test]
    fn the_first_zooms_drawn_ahead_are_the_closest_ones() {
        let steps: Vec<_> = neighbours(0.9).map(|zoom| ((letter_scale(zoom) / letter_scale(0.9)).log2() * LETTER_STEPS).round()).collect();
        assert_eq!((&steps[..4], steps.len()), (&[1., -1., 2., -2.][..], 16));
    }

    #[test]
    fn letters_stand_on_whole_and_half_pixels() {
        assert_eq!([10.1, 10.2, 10.4].map(|x| place(x, 2.)), [10., 10.25, 10.5]);
    }
}
