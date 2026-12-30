//! Finds the moment at which a recording can start over without a visible jump.
//!
//! The loop does not begin with the first picture, but a few pictures later. If no moment looks
//! and moves like that beginning, the last pictures fade into the first ones instead, and the
//! loop goes on with the picture that really followed them.

use std::collections::VecDeque;

use crate::pace::FRAME_TIME;

pub(crate) trait Picture {
    /// A few numbers for comparing pictures, always in the same amount.
    fn summary(&self) -> Vec<f32>;

    /// This picture for a `share` of 0, the other one for 1.
    fn mixed(&self, other: &Self, share: f32) -> Self;
}

pub(crate) struct Settings {
    /// The pictures before the loop begins, which a crossfade needs.
    pub overlap: usize,
    /// The pictures before and after a moment that are compared along with it.
    pub before: usize,
    pub after: usize,
    pub min_length: usize,
    pub max_distance: Distance,
    pub max_score: f64,
}

pub(crate) const SETTINGS: Settings = Settings {
    overlap: 6,
    before: 3,
    after: 3,
    min_length: 24,
    max_distance: Distance {
        moment: 0.035,
        appearance: 0.045,
        motion: 0.03,
    },
    max_score: 0.036,
};

/// How much two moments differ: in their own pictures, on average with the pictures around them,
/// and in the way these pictures change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Distance {
    pub moment: f64,
    pub appearance: f64,
    pub motion: f64,
}

impl Distance {
    fn between(a: &[&[f32]], b: &[&[f32]]) -> Distance {
        let appearances: Vec<f64> = a.iter().zip(b).map(|(a, b)| difference(a, b)).collect();
        let motion = a.windows(2).zip(b.windows(2)).map(|(a, b)| {
            let steps = a[0].iter().zip(a[1]).zip(b[0].iter().zip(b[1]));
            mean(steps.map(|((a0, a1), (b0, b1))| f64::from((a1 - a0) - (b1 - b0)).abs()))
        });
        Distance {
            moment: appearances[appearances.len() / 2],
            appearance: mean(appearances.iter().copied()),
            motion: mean(motion),
        }
    }

    fn score(self) -> f64 {
        0.65 * self.appearance + 0.35 * self.motion
    }

    fn is_within(self, limit: Distance) -> bool {
        self.moment <= limit.moment
            && self.appearance <= limit.appearance
            && self.motion <= limit.motion
    }
}

fn difference(a: &[f32], b: &[f32]) -> f64 {
    mean(a.iter().zip(b).map(|(a, b)| f64::from(a - b).abs()))
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (sum, count) = values.fold((0.0, 0u32), |(sum, count), value| (sum + value, count + 1));
    sum / f64::from(count.max(1))
}

/// The share of the first pictures in step `step` of a crossfade, slow at both ends.
fn crossfade_share(step: usize, steps: usize) -> f32 {
    let progress = step as f32 / (steps - 1) as f32;
    progress * progress * (3.0 - 2.0 * progress)
}

struct Taken<P> {
    picture: P,
    /// Only made when it is needed.
    summary: Option<Vec<f32>>,
    time: u64,
    tick: u32,
    index: usize,
}

struct Match {
    index: usize,
    time: u64,
    score: f64,
}

/// Receives the pictures of a recording and hands them back as soon as they certainly belong to
/// the loop or to nothing at all. Only a few pictures are kept.
pub(crate) struct LoopFinder<P> {
    settings: Settings,
    head: Vec<Taken<P>>,
    tail: VecDeque<Taken<P>>,
    /// Summaries and ticks around the beginning of the loop.
    beginning: Vec<(Vec<f32>, u32)>,
    /// The index of the first picture at which the loop may end.
    search_from: Option<usize>,
    best: Option<Match>,
    taken: usize,
    last_time: Option<u64>,
}

/// The last pictures of a loop. The loop starts over at `end`, so pictures from that time on are
/// left out, also those that were handed back before.
pub(crate) struct Ending<P> {
    pub pictures: Vec<(P, u64)>,
    pub end: u64,
}

impl<P: Picture> LoopFinder<P> {
    pub fn new(settings: Settings) -> Self {
        LoopFinder {
            settings,
            head: Vec::new(),
            tail: VecDeque::new(),
            beginning: Vec::new(),
            search_from: None,
            best: None,
            taken: 0,
            last_time: None,
        }
    }

    /// Whether there are enough pictures for a crossfade.
    pub fn is_ready(&self) -> bool {
        self.taken >= self.settings.overlap * 2
    }

    /// From now on, looks for the best moment to end the loop.
    pub fn begin_search(&mut self) {
        for taken in &mut self.tail {
            taken.summary.get_or_insert_with(|| taken.picture.summary());
        }
        self.search_from = Some(self.taken);
    }

    /// Takes the next picture with its time in microseconds and the number of its turn, which
    /// tells whether pictures were dropped. Returns a picture that can be saved.
    pub fn push(&mut self, picture: P, time: u64, tick: u32) -> Option<(P, u64)> {
        let Settings {
            overlap,
            before,
            after,
            ..
        } = self.settings;
        let index = self.taken;
        self.taken += 1;
        let around_beginning = (overlap - before..=overlap + after).contains(&index);
        let summary = (around_beginning || self.search_from.is_some()).then(|| picture.summary());
        if let Some(summary) = summary.as_ref().filter(|_| around_beginning) {
            self.beginning.push((summary.clone(), tick));
        }
        let taken = Taken {
            picture,
            summary,
            time,
            tick,
            index,
        };
        if index < overlap {
            self.head.push(taken);
            return None;
        }
        self.tail.push_back(taken);
        if let Some(found) = self.compare_newest()
            && self
                .best
                .as_ref()
                .is_none_or(|best| found.score < best.score)
        {
            self.best = Some(found);
        }
        if self.tail.len() <= (overlap + 1).max(before + after + 1) {
            return None;
        }
        let saved = self.tail.pop_front()?;
        self.last_time = Some(saved.time);
        Some((saved.picture, saved.time))
    }

    /// Compares the newest moment that already has pictures after it with the beginning.
    fn compare_newest(&self) -> Option<Match> {
        let Settings {
            overlap,
            before,
            after,
            min_length,
            max_distance,
            max_score,
        } = self.settings;
        let search_from = self.search_from?;
        let window = before + after + 1;
        if self.beginning.len() < window || self.tail.len() < window {
            return None;
        }
        let newest: Vec<_> = self.tail.range(self.tail.len() - window..).collect();
        let moment = newest[before];
        if moment.index < search_from.max(overlap + min_length) {
            return None;
        }
        // A dropped picture would look like a faster movement.
        let complete = |ticks: &[u32]| ticks.windows(2).all(|pair| pair[1] == pair[0] + 1);
        let (beginning, beginning_ticks): (Vec<&[f32]>, Vec<u32>) = self
            .beginning
            .iter()
            .map(|(summary, tick)| (summary.as_slice(), *tick))
            .unzip();
        let newest_ticks: Vec<u32> = newest.iter().map(|taken| taken.tick).collect();
        if !complete(&beginning_ticks) || !complete(&newest_ticks) {
            return None;
        }
        let summaries: Option<Vec<&[f32]>> = newest
            .iter()
            .map(|taken| taken.summary.as_deref())
            .collect();
        let distance = Distance::between(&beginning, &summaries?);
        let score = distance.score();
        (distance.is_within(max_distance) && score <= max_score).then_some(Match {
            index: moment.index,
            time: moment.time,
            score,
        })
    }

    /// Ends the loop at the best moment of the search, or with a crossfade if there is none or if
    /// `use_match` is false.
    pub fn finish(self, use_match: bool) -> Result<Ending<P>, String> {
        let overlap = self.settings.overlap;
        let is_ready = self.is_ready();
        let mut tail = self.tail;
        if let Some(best) = self.best.filter(|_| use_match) {
            tail.retain(|taken| taken.index < best.index);
            let pictures = tail
                .into_iter()
                .map(|taken| (taken.picture, taken.time))
                .collect();
            return Ok(Ending {
                pictures,
                end: best.time,
            });
        }
        if !is_ready {
            return Err("Capture is too short to create a smooth loop.".into());
        }
        let fading = tail.split_off(tail.len() - overlap);
        let mut pictures: Vec<_> = tail
            .into_iter()
            .map(|taken| (taken.picture, taken.time))
            .collect();
        let last_time = pictures.last().map(|&(_, time)| time).or(self.last_time);
        let mut end = last_time.map_or(fading[0].time, |time| time + FRAME_TIME);
        for (step, (old, new)) in fading.iter().zip(&self.head).enumerate() {
            let share = crossfade_share(step, overlap);
            pictures.push((old.picture.mixed(&new.picture, share), end));
            end += FRAME_TIME;
        }
        Ok(Ending { pictures, end })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    /// A picture that is only a number and counts how often it was summarized.
    #[derive(Clone)]
    struct Number(f32, Rc<Cell<usize>>);

    impl Picture for Number {
        fn summary(&self) -> Vec<f32> {
            self.1.set(self.1.get() + 1);
            vec![self.0]
        }

        fn mixed(&self, other: &Self, share: f32) -> Self {
            Number(self.0 + (other.0 - self.0) * share, self.1.clone())
        }
    }

    #[derive(Default)]
    struct Recording {
        finder: Option<LoopFinder<Number>>,
        summaries: Rc<Cell<usize>>,
        saved: Vec<(f32, u64)>,
        tick: u32,
    }

    impl Recording {
        fn finder(&mut self) -> &mut LoopFinder<Number> {
            self.finder.get_or_insert_with(|| {
                LoopFinder::new(Settings {
                    overlap: 2,
                    before: 1,
                    after: 1,
                    min_length: 2,
                    max_distance: Distance {
                        moment: 0.001,
                        appearance: 0.001,
                        motion: 0.001,
                    },
                    max_score: 0.001,
                })
            })
        }

        fn take(&mut self, numbers: &[f32]) {
            for &number in numbers {
                let picture = Number(number, self.summaries.clone());
                let (tick, time) = (self.tick, u64::from(self.tick) * FRAME_TIME);
                self.tick += 1;
                let saved = self.finder().push(picture, time, tick);
                self.saved
                    .extend(saved.map(|(picture, time)| (picture.0, time)));
            }
        }

        /// The numbers in the loop with their times, and when it starts over.
        fn finish(mut self, use_match: bool) -> Result<(Vec<f32>, Vec<u64>, u64), String> {
            let ending = self.finder.take().unwrap().finish(use_match)?;
            self.saved.extend(
                ending
                    .pictures
                    .into_iter()
                    .map(|(picture, time)| (picture.0, time)),
            );
            self.saved.retain(|&(_, time)| time < ending.end);
            let start = self.saved[0].1;
            let (numbers, times) = self
                .saved
                .into_iter()
                .map(|(number, time)| (number, time - start))
                .unzip();
            Ok((numbers, times, ending.end - start))
        }
    }

    #[test]
    fn a_crossfade_runs_smoothly_from_one_end_to_the_other() {
        let shares: Vec<f32> = (0..6).map(|step| crossfade_share(step, 6)).collect();
        assert_eq!((shares[0], shares[5]), (0.0, 1.0));
        assert!(shares.is_sorted_by(|a, b| a < b), "{shares:?}");
    }

    #[test]
    fn moments_are_compared_by_look_and_by_motion() {
        let rising: [&[f32]; 3] = [&[0.0, 0.0], &[1.0, 1.0], &[2.0, 2.0]];
        let rising_brighter: [&[f32]; 3] = [&[10.0, 10.0], &[11.0, 11.0], &[12.0, 12.0]];
        let falling: [&[f32]; 3] = [&[12.0, 12.0], &[11.0, 11.0], &[10.0, 10.0]];
        let same_motion = Distance::between(&rising, &rising_brighter);
        assert_eq!(
            same_motion,
            Distance {
                moment: 10.0,
                appearance: 10.0,
                motion: 0.0
            }
        );
        let other_motion = Distance::between(&rising, &falling);
        assert_eq!(
            other_motion,
            Distance {
                moment: 10.0,
                appearance: 10.0,
                motion: 2.0
            }
        );
        assert!(same_motion.score() < other_motion.score());
    }

    #[test]
    fn a_loop_ends_where_it_looks_and_moves_like_its_beginning() {
        let mut recording = Recording::default();
        recording.take(&[0.0, 1.0, 2.0, 3.0]);
        recording.finder().begin_search();
        recording.take(&[0.0, 1.0, 2.0, 3.0]);
        let (numbers, times, end) = recording.finish(true).unwrap();
        assert_eq!(numbers, [2.0, 3.0, 0.0, 1.0]);
        assert_eq!(times, [0, 33_333, 66_666, 99_999]);
        assert_eq!(end, 133_332);
    }

    #[test]
    fn pictures_after_a_match_are_left_out() {
        let mut recording = Recording::default();
        recording.take(&[0.0, 1.0, 2.0, 3.0]);
        recording.finder().begin_search();
        recording.take(&[0.0, 1.0, 2.0, 3.0, 9.0, 8.0, 7.0, 6.0, 5.0, 4.0]);
        let (numbers, _, end) = recording.finish(true).unwrap();
        assert_eq!(numbers, [2.0, 3.0, 0.0, 1.0]);
        assert_eq!(end, 133_332);
    }

    #[test]
    fn the_best_of_several_moments_wins() {
        let mut recording = Recording::default();
        recording.take(&[0.0, 1.0, 2.0, 3.0]);
        recording.finder().begin_search();
        recording.take(&[1.0005, 2.0005, 3.0005, 0.0, 1.0, 2.0, 3.0, 1.0, 2.0002, 3.0]);
        let (numbers, ..) = recording.finish(true).unwrap();
        assert_eq!(numbers, [2.0, 3.0, 1.0005, 2.0005, 3.0005, 0.0, 1.0]);
    }

    #[test]
    fn a_moment_before_the_search_does_not_count() {
        let mut recording = Recording::default();
        recording.take(&[0.0, 1.0, 2.0, 3.0, 9.0, 1.0, 2.0, 3.0]);
        recording.finder().begin_search();
        recording.take(&[7.0]);
        let (numbers, ..) = recording.finish(true).unwrap();
        assert_eq!(
            numbers,
            [2.0, 3.0, 9.0, 1.0, 2.0, 3.0, 1.0],
            "it fades instead"
        );
    }

    #[test]
    fn without_a_match_the_end_fades_into_the_beginning() {
        for use_match in [true, false] {
            let mut recording = Recording::default();
            recording.take(&[0.0, 1.0, 2.0, 3.0, 9.0, 8.0, 7.0, 6.0]);
            recording.finder().begin_search();
            let (numbers, times, end) = recording.finish(use_match).unwrap();
            assert_eq!(numbers, [2.0, 3.0, 9.0, 8.0, 7.0, 1.0]);
            assert_eq!(times, [0, 33_333, 66_666, 99_999, 133_332, 166_665]);
            assert_eq!(end, 199_998);
        }
    }

    #[test]
    fn a_match_is_not_used_when_the_user_ends_the_search() {
        let mut recording = Recording::default();
        recording.take(&[0.0, 1.0, 2.0, 3.0]);
        recording.finder().begin_search();
        recording.take(&[0.0, 1.0, 2.0, 3.0]);
        let (numbers, ..) = recording.finish(false).unwrap();
        assert_eq!(numbers, [2.0, 3.0, 0.0, 1.0, 2.0, 1.0]);
    }

    #[test]
    fn the_shortest_loop_is_only_a_crossfade() {
        let mut recording = Recording::default();
        recording.take(&[0.0, 1.0, 2.0]);
        assert!(!recording.finder().is_ready());
        recording.take(&[3.0]);
        assert!(recording.finder().is_ready());
        let (numbers, times, end) = recording.finish(false).unwrap();
        assert_eq!(
            (numbers.as_slice(), times.as_slice()),
            (&[2.0, 1.0][..], &[0, 33_333][..])
        );
        assert_eq!(end, 66_666);

        let mut too_short = Recording::default();
        too_short.take(&[0.0, 1.0, 2.0]);
        let error = too_short.finish(true).unwrap_err();
        assert_eq!(error, "Capture is too short to create a smooth loop.");
    }

    #[test]
    fn moments_with_dropped_pictures_do_not_match() {
        let numbers = [0.0, 1.0, 2.0, 3.0];
        for dropped_at_the_beginning in [true, false] {
            let mut recording = Recording::default();
            recording.take(&numbers[..2]);
            recording.tick += u32::from(dropped_at_the_beginning);
            recording.take(&numbers[2..]);
            recording.finder().begin_search();
            recording.take(&numbers[..2]);
            recording.tick += u32::from(!dropped_at_the_beginning);
            recording.take(&numbers[2..]);
            let (numbers, ..) = recording.finish(true).unwrap();
            assert_eq!(
                numbers,
                [2.0, 3.0, 0.0, 1.0, 2.0, 1.0],
                "{dropped_at_the_beginning}"
            );
        }
    }

    #[test]
    fn only_a_few_pictures_are_summarized_and_kept() {
        let mut recording = Recording::default();
        recording.take(&[0.0, 1.0, 2.0, 3.0, 4.0]);
        assert_eq!(
            recording.summaries.get(),
            3,
            "only those around the beginning"
        );
        recording.finder().begin_search();
        assert_eq!(
            recording.summaries.get(),
            4,
            "and those that the search starts with"
        );
        recording.take(&[5.0]);
        assert_eq!(recording.summaries.get(), 5);
        recording.take(&[9.0; 100]);
        let kept = Rc::strong_count(&recording.summaries) - 1;
        assert_eq!(kept, 2 + 3);
    }
}
