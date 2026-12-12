//! How the recorder stores a series and how the stored samples read: the hold of a value, the
//! aggregate buckets and the points of a chart.

/// How the recorder stores a series, in seconds: it reads every `interval` and stores a value
/// when it differs from the last stored one, and at least every `keepalive`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub interval: i64,
    pub keepalive: i64,
}

impl Timing {
    /// The longest a stored value holds until the next stored sample: the keepalive plus one
    /// interval, since a round may come up to one interval late.
    pub fn hold(&self) -> i64 {
        self.keepalive.max(1) + self.interval.max(1)
    }

    /// Whether the recorder stores `value` read at `t`, after the last stored sample `last` of its
    /// series: a new series, a changed value (`None` is a value too), or an unchanged value whose
    /// next reading could come later than the keepalive after the last stored sample. With the
    /// rounds `spacing` apart, at least an interval, the next one is expected that much later; a
    /// round may take up to twice as long as the one before, so the margin is the spacing beyond the
    /// interval, and the gap stays within `hold`.
    pub fn stores(&self, last: Option<(i64, Option<f64>)>, t: i64, value: Option<f64>, spacing: i64) -> bool {
        let spacing = spacing.max(self.interval);
        match last {
            None => true,
            Some((at, stored)) => stored != value || t + 2 * spacing - self.interval - at > self.keepalive,
        }
    }

    /// The end of the stretch a stored sample at `t` holds: until the next sample `next` when
    /// that comes within `hold`; without a next sample, up to `hold` while `now` is within it,
    /// since the recorder may still store the next one; otherwise one interval, and the rest
    /// is a gap.
    pub fn held_until(&self, t: i64, next: Option<i64>, now: i64) -> i64 {
        match next {
            Some(next) if next - t <= self.hold() => next,
            None if now.saturating_sub(t) <= self.hold() => t + self.hold(),
            _ => t + self.interval.max(1),
        }
    }
}

/// The timings the samples were stored with, each from its time on; the first one also before
/// it, and `fallback` where none is recorded. A sample holds by the timing in effect at its time,
/// so a changed setting does not change how the samples before it read.
#[derive(Clone, Debug, PartialEq)]
pub struct Timings {
    periods: Vec<(i64, Timing)>,
}

impl Timings {
    pub fn new(mut periods: Vec<(i64, Timing)>, fallback: Timing) -> Timings {
        periods.sort_by_key(|p| p.0);
        if periods.is_empty() {
            periods.push((i64::MIN, fallback));
        }
        Timings { periods }
    }

    /// One timing for every sample.
    pub fn single(timing: Timing) -> Timings {
        Timings::new(Vec::new(), timing)
    }

    /// The timing in effect at `t`.
    pub fn at(&self, t: i64) -> Timing {
        let index = self.periods.partition_point(|p| p.0 <= t);
        self.periods[index.saturating_sub(1)].1
    }

    /// `Timing::held_until` with the timing in effect at `t`.
    pub fn held_until(&self, t: i64, next: Option<i64>, now: i64) -> i64 {
        self.at(t).held_until(t, next, now)
    }

    /// The longest hold of any timing: how far before a time a sample may hold into it.
    pub fn longest_hold(&self) -> i64 {
        self.periods.iter().map(|p| p.1.hold()).max().unwrap_or(1)
    }

    /// The earliest time of a sample that may still hold on at `now`: a sample stored later, or
    /// the lack of one, can still change how long it holds.
    pub fn open_from(&self, now: i64) -> i64 {
        let mut open = now;
        for (i, (since, timing)) in self.periods.iter().enumerate() {
            let until = self.periods.get(i + 1).map_or(i64::MAX, |p| p.0);
            let candidate = (*since).max(now.saturating_sub(timing.hold()));
            if candidate < until {
                open = open.min(candidate);
            }
        }
        open
    }
}

/// Minimum, time-weighted average and maximum of one series in one bucket, and the number of
/// stored values in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Bucket {
    pub bucket: i64,
    pub min: Option<f64>,
    pub avg: Option<f64>,
    pub max: Option<f64>,
    pub n: i64,
}

/// The buckets of `length` seconds within `[from, to)` of one series, in time order. Every stored
/// value holds as `Timings::held_until` says, so a bucket without a stored sample gets the value
/// held into it. A bucket exists where a sample is stored or a value holds; one with only missing
/// values has no minimum, average or maximum. `samples` reach back the longest hold before `from`
/// and up to `now` or the longest hold after `to`, so every value holding into the range is known.
pub fn buckets(samples: &[(i64, Option<f64>)], timings: &Timings, length: i64, from: i64, to: i64, now: i64) -> Vec<Bucket> {
    let start = |t: i64| t - t.rem_euclid(length);
    // per bucket: minimum, maximum, value times seconds, seconds with a value, stored values
    let mut folded: std::collections::BTreeMap<i64, (Option<f64>, Option<f64>, f64, i64, i64)> = std::collections::BTreeMap::new();
    for (i, (t, value)) in samples.iter().enumerate() {
        if *t >= to {
            break;
        }
        if *t >= from {
            let entry = folded.entry(start(*t)).or_default();
            entry.4 += i64::from(value.is_some());
        }
        let Some(v) = value else { continue };
        // a value still holding counts up to the present, at least its own interval
        let own = *t + timings.at(*t).interval.max(1);
        let end = timings.held_until(*t, samples.get(i + 1).map(|s| s.0), now).min(to).min(now.max(own));
        let mut at = (*t).max(from);
        while at < end {
            let bucket = start(at);
            let until = (bucket + length).min(end);
            let entry = folded.entry(bucket).or_default();
            entry.0 = Some(entry.0.map_or(*v, |m| m.min(*v)));
            entry.1 = Some(entry.1.map_or(*v, |m| m.max(*v)));
            entry.2 += v * (until - at) as f64;
            entry.3 += until - at;
            at = until;
        }
    }
    folded
        .into_iter()
        .map(|(bucket, (min, max, sum, seconds, n))| Bucket { bucket, min, avg: (seconds > 0).then(|| sum / seconds as f64), max, n })
        .collect()
}

/// The points of one series within `[from, to]` for a chart, the same as when every reading was
/// stored: each stored value once per interval from its sample on, for as long as it holds and
/// up to the present; a missing value is one point without value. `samples` reach back the
/// longest hold before `from` and the longest hold after `to`.
pub fn held_points(samples: &[(i64, Option<f64>)], timings: &Timings, from: i64, to: i64, now: i64) -> Vec<(i64, Option<f64>)> {
    let mut points: Vec<(i64, Option<f64>)> = Vec::new();
    for (i, (t, value)) in samples.iter().enumerate() {
        if *t > to {
            break;
        }
        let interval = timings.at(*t).interval.max(1);
        let end = match value {
            Some(_) => timings.held_until(*t, samples.get(i + 1).map(|s| s.0), now).min(now.saturating_add(1)).max(*t + 1),
            None => *t + 1,
        };
        // the first reading time of this sample at or after `from`
        let mut at = if *t >= from { *t } else { *t + (from - *t + interval - 1) / interval * interval };
        while at < end && at <= to {
            points.push((at, *value));
            at += interval;
        }
    }
    points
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
