//! Turns the log of a movement into the measurements of CONSTRAINTS.md.

use crate::app::{Event, Frame, Log};

#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    /// Refreshes that should have shown an input and did not.
    pub missed: usize,
    /// Refreshes without a new frame because no input was waiting.
    pub nothing_due: usize,
    /// Milliseconds that frames came late, for each second of movement.
    pub late: f64,
    /// The longest time between two frames that moved, in refreshes. Times without a waiting input do not count.
    pub worst_gap: f64,
    /// Milliseconds from the moment the app received each input to the moment the display showed it.
    pub delays: Vec<f64>,
    /// The same from the moment the input was sent.
    pub delays_from_sent: Vec<f64>,
    pub frames: usize,
}

/// Times on the display are off by a small fraction of a refresh.
const TOLERANCE: f64 = 0.1;
/// Two refreshes from input to display is the floor on this Mac, so an input is due after two.
const DUE: f64 = 2.;

/// `is_selection` is for text selection, which does not change while the pointer stays over one letter. Then every
/// frame that was drawn after a new input counts.
pub fn motion(log: &Log, start: f64, end: f64, interval: f64, is_selection: bool) -> Option<Motion> {
    let events: Vec<&Event> = log.events.iter().filter(|event| event.sent >= start && event.sent <= end).collect();
    let (first, last) = (events.first()?, events.last()?);
    // Otherwise only frames that show something else than the frame before them are movement.
    let mut before: Option<&Frame> = log.frames.iter().rfind(|frame| frame.event < first.id);
    let mut frames: Vec<&Frame> = vec![];
    for frame in log.frames.iter().filter(|frame| frame.event >= first.id && frame.shown <= last.received + 0.2) {
        if before.is_none_or(|before| if is_selection { before.event != frame.event } else { before.state != frame.state }) {
            frames.push(frame);
        }
        before = Some(frame);
    }
    let (mut missed, mut nothing_due, mut late, mut worst_gap) = (0, 0, 0., 1f64);
    for pair in frames.windows(2) {
        let gap = (pair[1].shown - pair[0].shown) / interval;
        let mut has_missed = false;
        for step in 1..gap.round() as usize {
            let refresh = pair[0].shown + step as f64 * interval;
            // What this refresh had to show: the inputs since the last frame that arrived early enough.
            let due = events.iter().filter(|event| event.id > pair[0].event && event.received + (DUE - TOLERANCE) * interval <= refresh);
            let (count, x, y) = due.fold((0, 0., 0.), |(count, x, y), event| (count + 1, x + event.moved.0, y + event.moved.1));
            // Inputs that cancel each other out, such as one step down and one step up, leave nothing to show.
            if count > 0 && (is_selection || (x, y) != (0., 0.)) {
                (missed, has_missed) = (missed + 1, true);
            } else {
                nothing_due += 1;
            }
        }
        if has_missed || gap.round() <= 1. {
            worst_gap = worst_gap.max(gap);
            late += (gap - 1.).max(0.) * interval;
        }
    }
    let shown = |event: &&Event| log.frames.iter().find(|frame| frame.event >= event.id).map(|frame| frame.shown);
    // An input nobody ever saw counts as very late, so that it cannot hide.
    let delay = |from: fn(&Event) -> f64| events.iter().map(|event| shown(event).map_or(1000., |shown| (shown - from(event)) * 1000.)).collect();
    let seconds = frames.last()?.shown - frames.first()?.shown;
    Some(Motion {
        missed,
        nothing_due,
        late: late * 1000. / seconds.max(interval),
        worst_gap,
        delays: delay(|event| event.received),
        delays_from_sent: delay(|event| event.sent),
        frames: frames.len(),
    })
}

/// The longest step of the main thread in a time range, in milliseconds.
pub fn longest_block(log: &Log, start: f64, end: f64) -> f64 {
    log.busy.iter().filter(|busy| busy.end >= start && busy.start <= end).map(|busy| busy.longest * 1000.).fold(0., f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    const REFRESH: f64 = 1. / 60.;

    /// One input for each refresh, shown two refreshes later, unless `edit` changes the log.
    fn log(edit: impl FnOnce(&mut Log)) -> Motion {
        let mut log = Log::default();
        for i in 0..60u64 {
            let at = 10. + i as f64 * REFRESH;
            log.events.push(Event { id: i + 1, sent: at - 0.004, received: at, moved: (0., 8.) });
            log.frames.push(Frame { event: i + 1, shown: at + 2. * REFRESH, state: vec![i as f64] });
        }
        edit(&mut log);
        motion(&log, 9., 12., REFRESH, false).unwrap()
    }

    #[test]
    fn a_smooth_movement_misses_nothing() {
        let motion = log(|_| {});
        assert_eq!((motion.missed, motion.nothing_due, motion.frames), (0, 0, 60));
        assert!(motion.late < 0.01 && motion.worst_gap < 1.01 && (motion.delays[30] - 33.33).abs() < 0.1);
    }

    #[test]
    fn a_frame_that_never_came_is_a_missed_refresh() {
        let motion = log(|log| drop(log.frames.remove(20)));
        assert_eq!((motion.missed, motion.nothing_due), (1, 0));
        assert!((motion.worst_gap - 2.).abs() < 0.01 && motion.late > 10.);
    }

    #[test]
    fn a_frame_that_shows_no_movement_is_a_missed_refresh() {
        let motion = log(|log| log.frames[20].state = log.frames[19].state.clone());
        assert_eq!(motion.missed, 1);
    }

    #[test]
    fn inputs_that_cancel_each_other_out_have_nothing_to_show() {
        let still = |log: &mut Log| {
            log.events[20].moved = (0., 0.);
            log.frames[20].state = log.frames[19].state.clone();
        };
        let motion = log(still);
        assert_eq!((motion.missed, motion.nothing_due), (0, 1));
    }

    #[test]
    fn a_pause_in_the_input_is_not_a_missed_refresh() {
        let motion = log(|log| {
            log.events.drain(20..25);
            log.frames.drain(20..25);
        });
        assert_eq!((motion.missed, motion.nothing_due), (0, 5));
        assert!(motion.worst_gap < 1.01);
    }

    #[test]
    fn frames_that_come_one_refresh_late_are_missed_once_and_slow() {
        let motion = log(|log| log.frames.iter_mut().skip(30).for_each(|frame| frame.shown += REFRESH));
        assert_eq!(motion.missed, 1);
        assert!((motion.delays[40] - 50.).abs() < 0.1);
    }
}
