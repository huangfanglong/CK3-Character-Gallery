//! The time of effects that run once.

use std::time::Duration;

use rune::Tx;

/// An effect that was started.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// The time of [`Tx::t`], the clock of shaders. It stands still while nothing moves in the
    /// window, so it is behind the other one.
    pub started: f64,
    /// The time of [`Tx::clock`].
    ends: f64,
}

impl Moment {
    /// Starts an effect that takes this many seconds.
    pub fn start(seconds: f64, tx: &mut Tx) -> Moment {
        tx.wake_after(Duration::from_secs_f64(seconds + 0.05));
        Moment {
            started: tx.t(),
            ends: tx.clock() + seconds,
        }
    }

    pub fn is_over(self, now: f64) -> bool {
        now >= self.ends
    }
}
