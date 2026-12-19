//! How the recorder stores a series and how the stored samples read: the hold of a value, the
//! aggregate buckets and the points of a chart.

pub use mrw_time::sampling::{Bucket, Timing, Timings, buckets};

pub fn held_points(samples: &[(i64, Option<f64>)], timings: &Timings, from: i64, to: i64, now: i64) -> Vec<(i64, Option<f64>)> {
    mrw_time::sampling::held_points(samples, timings, from, to, now, mrw_time::sampling::GapMarkers::StoredOnly)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_value_holds_until_the_next_one_within_keepalive_and_one_interval() {
        let timing = Timing { interval: 60, keepalive: 900 };
        assert_eq!(timing.hold(), 960);
        assert_eq!(timing.held_until(0, Some(960), i64::MAX), 960, "the next sample within the hold");
        assert_eq!(timing.held_until(0, Some(961), i64::MAX), 60, "a longer silence is a gap after one interval");
        assert_eq!(timing.held_until(0, None, 500), 960, "the recorder may still store the next sample");
        assert_eq!(timing.held_until(0, None, 961), 60, "the recorder stopped");
        let stored = Some((0, Some(1.0)));
        assert!(timing.stores(None, 0, Some(1.0), 60), "a new series");
        assert!(!timing.stores(stored, 840, Some(1.0), 60), "the next reading at 900 is within the keepalive");
        assert!(timing.stores(stored, 900, Some(1.0), 60), "the keepalive");
        assert!(timing.stores(stored, 600, Some(1.0), 400), "rounds 400 s apart: the next one would come too late");
        assert!(timing.stores(stored, 60, None, 60), "a missing value is a change");
        let timings = Timings::single(timing);
        let samples = [(0, Some(1.0)), (900, Some(3.0))];
        let b = buckets(&samples, &timings, 300, 0, 1800, 1500);
        let found: Vec<(i64, Option<f64>, i64)> = b.iter().map(|b| (b.bucket, b.avg, b.n)).collect();
        assert_eq!(found, vec![(0, Some(1.0), 1), (300, Some(1.0), 0), (600, Some(1.0), 0), (900, Some(3.0), 1), (1200, Some(3.0), 0)], "held values fill the buckets up to the present");
        let points = held_points(&samples, &timings, 600, 1800, 1500);
        let expected: Vec<(i64, Option<f64>)> = (600..=1500).step_by(60).map(|t| (t, Some(if t < 900 { 1.0 } else { 3.0 }))).collect();
        assert_eq!(points, expected);
        assert_eq!(held_points(&[(0, Some(1.0)), (2000, Some(3.0))], &timings, 0, 2000, 5000), vec![(0, Some(1.0)), (2000, Some(3.0))], "a gap after one interval");
        let changed = Timings::new(vec![(0, timing), (1000, Timing { interval: 60, keepalive: 60 })], timing);
        assert_eq!((changed.at(999).hold(), changed.at(1000).hold(), changed.longest_hold()), (960, 120, 960));
        assert_eq!(changed.held_until(500, Some(1400), i64::MAX), 1400, "a sample before the change holds by the timing of its time");
        assert_eq!(changed.open_from(1050), 90, "the samples before the change may still hold on for 960 s");
    }
}
