//! Keeps the rate of 30 pictures a second.

use std::thread;
use std::time::{Duration, Instant};

use crate::settings::FRAMES_PER_SECOND;

/// Microseconds from one picture to the next.
pub(crate) const FRAME_TIME: u64 = 1_000_000 / FRAMES_PER_SECOND as u64;

/// A clock that tests can replace.
pub(crate) trait Clock {
    /// The time since some moment in the past.
    fn now(&self) -> Duration;

    /// Returns at once if the time has passed.
    fn sleep_until(&self, time: Duration);
}

pub(crate) struct SystemClock(Instant);

impl SystemClock {
    pub fn start() -> SystemClock {
        SystemClock(Instant::now())
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn sleep_until(&self, time: Duration) {
        thread::sleep(time.saturating_sub(self.now()));
    }
}

/// Gives out turns for taking pictures. The first one begins with the pace itself.
pub(crate) struct Pace<C> {
    clock: C,
    start: Duration,
    turn: u32,
}

impl<C: Clock> Pace<C> {
    pub fn start(clock: C) -> Pace<C> {
        Pace {
            start: clock.now(),
            turn: 0,
            clock,
        }
    }

    /// Waits for the next turn and returns its number and the time since the start. A late turn
    /// begins at once, and turns that have passed completely are dropped.
    pub fn wait(&mut self) -> (u32, Duration) {
        let current = self.elapsed().as_micros() as u64 / FRAME_TIME;
        self.turn = (self.turn + 1).max(current as u32);
        let due = Duration::from_micros(u64::from(self.turn) * FRAME_TIME);
        self.clock.sleep_until(self.start + due);
        (self.turn, self.elapsed())
    }

    fn elapsed(&self) -> Duration {
        self.clock.now() - self.start
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    /// A clock that only moves when something takes time.
    #[derive(Clone, Default)]
    pub(crate) struct TestClock(Rc<Cell<Duration>>);

    impl TestClock {
        pub fn pass(&self, milliseconds: u64) {
            self.0
                .set(self.0.get() + Duration::from_millis(milliseconds));
        }
    }

    impl Clock for TestClock {
        fn now(&self) -> Duration {
            self.0.get()
        }

        fn sleep_until(&self, time: Duration) {
            self.0.set(self.0.get().max(time));
        }
    }

    /// The numbers and times in milliseconds of the turns, if the work in each one takes so long.
    fn turns(work: &[u64]) -> Vec<(u32, u128)> {
        let clock = TestClock::default();
        clock.pass(5_000);
        let mut pace = Pace::start(clock.clone());
        work.iter()
            .map(|&milliseconds| {
                clock.pass(milliseconds);
                let (turn, elapsed) = pace.wait();
                (turn, elapsed.as_millis())
            })
            .collect()
    }

    #[test]
    fn turns_come_at_a_steady_rate() {
        assert_eq!(
            turns(&[0, 30, 1, 33]),
            [(1, 33), (2, 66), (3, 99), (4, 133)]
        );
    }

    #[test]
    fn a_late_turn_begins_at_once_and_the_next_one_is_on_time_again() {
        assert_eq!(turns(&[50, 10, 10]), [(1, 50), (2, 66), (3, 99)]);
    }

    #[test]
    fn turns_that_passed_completely_are_dropped() {
        assert_eq!(turns(&[140, 10]), [(4, 140), (5, 166)]);
        // Work that always takes a little too long loses only every few turns one.
        let numbers: Vec<u32> = turns(&[40; 8]).into_iter().map(|(turn, _)| turn).collect();
        assert_eq!(numbers, [1, 2, 3, 4, 6, 7, 8, 9]);
    }
}
