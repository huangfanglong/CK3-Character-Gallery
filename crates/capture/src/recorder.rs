use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadInformation, THREAD_POWER_THROTTLING_CURRENT_VERSION,
    THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE, ThreadPowerThrottling,
};

use crate::encoder::Encoder;
use crate::frame::Frame;
use crate::geometry::Crop;
use crate::grabber::{Grabber, RETRIES_IN_RECORDING};
use crate::loops::{LoopFinder, SETTINGS};
use crate::mp4;
use crate::pace::{Clock, Pace, SystemClock};
use crate::settings::{MAX_DURATION, MAX_FRAMES, PORTRAIT_SIZE, loop_search_seconds};

/// A moment can only be judged with the three pictures after it, also the last one of a search.
const SEARCH_LOOKAHEAD: Duration = Duration::from_millis(100);

/// What a recording reports. Times are milliseconds since 1970.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The first picture was taken.
    Started { at: u64 },
    /// Looks for a smooth loop, but not longer than this.
    Searching { until: u64 },
    /// No more pictures are taken.
    Saving,
    /// The complete video as an MP4 file.
    Finished(Vec<u8>),
    /// There is no video. The text is meant for the user.
    Failed(String),
}

/// Records the game as a video that loops without a visible jump. Dropping it cancels the
/// recording and discards it.
pub struct Recorder {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    presses: AtomicU32,
    is_cancelled: AtomicBool,
    picture: Mutex<Option<Arc<Frame>>>,
}

impl Shared {
    fn picture(&self) -> MutexGuard<'_, Option<Arc<Frame>>> {
        self.picture.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Recorder {
    /// Records the frame of a window on a thread of its own, which also delivers the events. The
    /// last one is `Finished` or `Failed`.
    pub fn start(
        hwnd: isize,
        crop: Crop,
        loop_search_seconds: u32,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> Recorder {
        let recorder = Recorder {
            shared: Arc::default(),
        };
        let shared = recorder.shared.clone();
        thread::spawn(move || {
            let report = |event| {
                if !shared.is_cancelled.load(Ordering::Relaxed) {
                    on_event(event);
                }
            };
            let video = catch_unwind(AssertUnwindSafe(|| {
                record_window(hwnd, crop, loop_search_seconds, &shared, &report)
            }));
            match video {
                Ok(Ok(Some(video))) => report(Event::Finished(video)),
                Ok(Ok(None)) => {}
                Ok(Err(message)) => report(Event::Failed(message)),
                Err(_) => report(Event::Failed(
                    "Cursor-free CK3 capture stopped unexpectedly.".into(),
                )),
            }
        });
        recorder
    }

    /// The first call starts the search for a smooth loop. The second one ends the recording at
    /// once with a crossfade; a very short one first waits until it has enough pictures.
    pub fn press(&self) {
        self.shared.presses.fetch_add(1, Ordering::Relaxed);
    }

    /// The last picture that was recorded, for showing it meanwhile. A preview at the same time
    /// would slow the recording down.
    pub fn picture(&self) -> Option<Arc<Frame>> {
        self.shared.picture().clone()
    }
}

impl Drop for Recorder {
    /// Does not wait for the thread, which ends with its next picture.
    fn drop(&mut self) {
        self.shared.is_cancelled.store(true, Ordering::Relaxed);
    }
}

fn record_window(
    hwnd: isize,
    crop: Crop,
    seconds: u32,
    shared: &Shared,
    report: &impl Fn(Event),
) -> Result<Option<Vec<u8>>, String> {
    keep_full_speed();
    let mut encoder = Encoder::open(PORTRAIT_SIZE as u16, PORTRAIT_SIZE as u16)?;
    let mut grabber = Grabber::open(hwnd)?;
    let search_time = Duration::from_secs(loop_search_seconds(seconds.into()).into());
    let end = record(
        || {
            let picture = grabber.grab(Some(crop), PORTRAIT_SIZE, PORTRAIT_SIZE);
            // From now on, taking one again must not cost the turn of the next one.
            grabber.retries = RETRIES_IN_RECORDING;
            picture
        },
        |picture, time| encoder.encode(picture, time),
        SystemClock::start(),
        search_time,
        shared,
        report,
    )?;
    end.map(|end| mp4::write(&encoder.finish()?, end))
        .transpose()
}

/// Takes pictures until the loop is complete and passes on those that belong to it. Returns the
/// time at which the loop starts over, or nothing if the recording was cancelled.
fn record(
    mut grab: impl FnMut() -> Result<Frame, String>,
    mut encode: impl FnMut(&Frame, u64) -> Result<(), String>,
    clock: impl Clock,
    search_time: Duration,
    shared: &Shared,
    report: &impl Fn(Event),
) -> Result<Option<u64>, String> {
    let mut take = || {
        let picture = Arc::new(grab()?);
        *shared.picture() = Some(picture.clone());
        Ok::<_, String>(picture)
    };
    let mut finder = LoopFinder::new(SETTINGS);
    let mut pace = Pace::start(clock);
    let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
    let started = since_1970.unwrap_or_default().as_millis() as u64;
    finder.push(take()?, 0, 0);
    report(Event::Started { at: started });

    let mut end = MAX_DURATION;
    let mut is_searching = false;
    let use_match = loop {
        let (turn, elapsed) = pace.wait();
        if shared.is_cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let presses = shared.presses.load(Ordering::Relaxed);
        if presses > 0 && !is_searching {
            is_searching = true;
            finder.begin_search();
            end = end.min(elapsed + search_time + SEARCH_LOOKAHEAD);
            report(Event::Searching {
                until: started + end.as_millis() as u64,
            });
        }
        if presses > 1 && finder.is_ready() {
            break false;
        }
        if turn >= MAX_FRAMES || elapsed >= end {
            break true;
        }
        if let Some((picture, time)) = finder.push(take()?, elapsed.as_micros() as u64, turn) {
            encode(&picture, time)?;
        }
    };
    report(Event::Saving);
    let ending = finder.finish(use_match)?;
    for (picture, time) in &ending.pictures {
        encode(picture, *time)?;
    }
    Ok(Some(ending.end))
}

/// Windows slows programs down while their windows are covered, and here the game covers them.
fn keep_full_speed() {
    let state = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    let (data, size) = ((&raw const state).cast(), size_of_val(&state) as u32);
    // SAFETY: `state` has the type and size that belong to this kind of information.
    unsafe { SetThreadInformation(GetCurrentThread(), ThreadPowerThrottling, data, size) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoder::MISSING;
    use crate::geometry::{Rect, Size};
    use crate::pace::FRAME_TIME;
    use crate::pace::tests::TestClock;
    use crate::testing::player::{self, Stored};
    use crate::testing::window::TestWindow;
    use std::cell::RefCell;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
    use std::time::Instant;

    const PATIENCE: Duration = Duration::from_secs(10);

    /// What came out of a recording with a clock and pictures of its own.
    struct Outcome {
        result: Result<Option<u64>, String>,
        events: Vec<Event>,
        /// How many pictures were taken.
        taken: usize,
        /// The times and brightnesses of the pictures that were encoded.
        encoded: Vec<(u64, u8)>,
    }

    impl Outcome {
        /// The pictures in the loop. It must end after the last one.
        fn in_loop(&self) -> Vec<(u64, u8)> {
            let end = self.result.clone().unwrap().unwrap();
            self.encoded
                .iter()
                .copied()
                .filter(|&(time, _)| time < end)
                .collect()
        }

        /// The names and times of the events, counted from the start.
        fn timeline(&self) -> Vec<(&'static str, u64)> {
            let mut start = 0;
            let mut timeline = Vec::new();
            for event in &self.events {
                timeline.push(match event {
                    Event::Started { at } => {
                        start = *at;
                        ("started", 0)
                    }
                    Event::Searching { until } => ("searching until", until - start),
                    Event::Saving => ("saving", 0),
                    event => panic!("{event:?} comes after the recording"),
                });
            }
            timeline
        }
    }

    /// Records gray pictures. `brightness` gets the number of the picture that is being taken and
    /// can press, cancel, or let time pass.
    fn run(
        search_seconds: u64,
        brightness: impl Fn(usize, &Shared, &TestClock) -> Result<u8, String>,
    ) -> Outcome {
        let (shared, clock) = (Shared::default(), TestClock::default());
        let (events, encoded) = (RefCell::new(Vec::new()), RefCell::new(Vec::new()));
        let mut taken = 0;
        let result = record(
            || {
                let level = brightness(taken, &shared, &clock)?;
                taken += 1;
                let pixels = [level, level, level, 255].repeat(32 * 32);
                Ok(Frame {
                    width: 32,
                    height: 32,
                    pixels,
                })
            },
            |picture, time| {
                encoded.borrow_mut().push((time, picture.pixels[0]));
                Ok(())
            },
            clock.clone(),
            Duration::from_secs(search_seconds),
            &shared,
            &|event| events.borrow_mut().push(event),
        );
        Outcome {
            result,
            events: events.into_inner(),
            taken,
            encoded: encoded.into_inner(),
        }
    }

    fn press(shared: &Shared) {
        shared.presses.fetch_add(1, Ordering::Relaxed);
    }

    /// A movement that starts over every 40 pictures.
    fn wave(index: usize) -> u8 {
        let step = index % 40;
        100 + 4 * step.min(40 - step) as u8 + if step < 20 { 2 } else { 0 }
    }

    /// A movement that never repeats.
    fn rise(index: usize) -> u8 {
        (index / 3) as u8
    }

    #[test]
    fn the_first_press_starts_a_search_that_finds_the_loop() {
        let outcome = run(10, |index, shared, _| {
            if index == 20 {
                press(shared);
            }
            Ok(wave(index))
        });
        // Pressed during the picture at 666 ms, noticed at the next one.
        assert_eq!(
            outcome.timeline(),
            [("started", 0), ("searching until", 10_799), ("saving", 0)]
        );
        // The loop begins with the seventh picture and contains the movement once.
        let expected: Vec<(u64, u8)> = (6..46)
            .map(|index| (index as u64 * FRAME_TIME, wave(index)))
            .collect();
        assert_eq!(outcome.in_loop(), expected);
        assert_eq!(outcome.result, Ok(Some(46 * FRAME_TIME)));
        assert_eq!(
            outcome.taken, 325,
            "it uses the whole time for the best loop"
        );
    }

    #[test]
    fn the_second_press_ends_the_recording_with_a_crossfade() {
        let outcome = run(10, |index, shared, _| {
            if index == 20 || index == 60 {
                press(shared);
            }
            Ok(wave(index))
        });
        assert_eq!(outcome.taken, 61);
        assert_eq!(outcome.result, Ok(Some(61 * FRAME_TIME)));
        let shown = outcome.in_loop();
        assert_eq!(shown.len(), 61 - 6);
        assert_eq!(
            shown[..49],
            (6..55)
                .map(|index| (index as u64 * FRAME_TIME, wave(index)))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            shown[49].1,
            wave(55),
            "it starts with what was recorded last"
        );
        assert_eq!(
            shown[54].1,
            wave(5),
            "and ends with what comes before the first picture"
        );
    }

    #[test]
    fn a_very_short_recording_waits_until_it_is_usable() {
        let outcome = run(2, |index, shared, _| {
            if index < 2 {
                press(shared);
            }
            Ok(rise(index))
        });
        assert_eq!(outcome.taken, 12);
        assert_eq!(
            outcome.timeline(),
            [("started", 0), ("searching until", 2_133), ("saving", 0)]
        );
        assert_eq!(outcome.in_loop().len(), 6);
        assert_eq!(outcome.result, Ok(Some(12 * FRAME_TIME)));
    }

    #[test]
    fn a_recording_without_a_press_ends_at_the_limit() {
        let outcome = run(2, |index, _, _| Ok(rise(index)));
        assert_eq!(outcome.timeline(), [("started", 0), ("saving", 0)]);
        assert_eq!(outcome.taken, 750);
        assert_eq!(outcome.result, Ok(Some(750 * FRAME_TIME)));
        assert_eq!(outcome.in_loop().len(), 744);
    }

    #[test]
    fn a_search_never_goes_beyond_the_limit_but_its_loop_counts() {
        let outcome = run(10, |index, shared, _| {
            if index == 600 {
                press(shared);
            }
            Ok(wave(index))
        });
        assert_eq!(
            outcome.timeline(),
            [("started", 0), ("searching until", 25_000), ("saving", 0)]
        );
        assert_eq!(outcome.taken, 750);
        assert_eq!(outcome.result, Ok(Some(606 * FRAME_TIME)));
    }

    #[test]
    fn a_late_picture_keeps_its_time_and_a_missed_one_is_left_out() {
        let outcome = run(2, |index, shared, clock| {
            match index {
                20 => clock.pass(50),  // The next picture is late,
                30 => clock.pass(110), // and here two are missed.
                40 => press(shared),
                50 => press(shared),
                _ => {}
            }
            Ok(rise(index))
        });
        let times: Vec<u64> = outcome
            .in_loop()
            .iter()
            .map(|&(time, _)| time / 1_000)
            .collect();
        assert_eq!(times[..3], [199, 233, 266]);
        // The pictures 19 to 23, which begin with the seventh picture.
        assert_eq!(times[13..18], [633, 666, 716, 733, 766]);
        assert_eq!(times[23..27], [966, 999, 1_109, 1_133]);
    }

    #[test]
    fn an_error_ends_the_recording() {
        let outcome = run(2, |index, _, _| {
            if index == 30 {
                Err("CK3 capture resolution changed.".into())
            } else {
                Ok(rise(index))
            }
        });
        assert_eq!(
            outcome.result,
            Err("CK3 capture resolution changed.".into())
        );
        assert_eq!(outcome.timeline(), [("started", 0)]);
        let outcome = run(2, |_, _, _| Err("no picture".into()));
        assert_eq!(
            (outcome.result, outcome.events),
            (Err("no picture".into()), Vec::new())
        );
    }

    #[test]
    fn a_failing_encoder_ends_the_recording() {
        let shared = Shared::default();
        let result = record(
            || {
                Ok(Frame {
                    width: 32,
                    height: 32,
                    pixels: vec![255; 32 * 32 * 4],
                })
            },
            |_, time| {
                if time < 1_000_000 {
                    Ok(())
                } else {
                    Err("Video recording failed.".into())
                }
            },
            TestClock::default(),
            Duration::from_secs(2),
            &shared,
            &|event| assert!(matches!(event, Event::Started { .. }), "{event:?}"),
        );
        assert_eq!(result, Err("Video recording failed.".into()));
    }

    #[test]
    fn a_cancelled_recording_ends_with_nothing() {
        let outcome = run(2, |index, shared, _| {
            if index == 30 {
                shared.is_cancelled.store(true, Ordering::Relaxed);
            }
            Ok(rise(index))
        });
        assert_eq!((outcome.result, outcome.taken), (Ok(None), 31));
    }

    const BACKGROUND: [u8; 4] = [40, 60, 90, 255];
    const BAR: [u8; 4] = [230, 220, 200, 255];

    /// Opens a window in which a bar passes from left to right once a second.
    fn open_window() -> TestWindow {
        let start = Instant::now();
        TestWindow::open("Test", 640, 480, move |painter| {
            let (width, height) = (painter.width, painter.height);
            let area = |x, width| Rect {
                x,
                y: 0,
                width,
                height,
            };
            painter.fill(area(0, width), BACKGROUND);
            let progress = start.elapsed().as_secs_f64().fract();
            painter.fill(area((f64::from(width) * progress) as i32 - 30, 60), BAR);
        })
    }

    /// Records the middle of the window. Returns nothing if this computer cannot record, and
    /// otherwise the time of the start as well.
    fn start(window: &TestWindow) -> Option<(Recorder, Receiver<Event>, u64)> {
        let (send, events) = mpsc::channel();
        let crop = Crop::largest(Size {
            width: 640,
            height: 480,
        });
        let recorder = Recorder::start(window.hwnd, crop, 1, move |event| {
            let _ = send.send(event);
        });
        match events.recv_timeout(PATIENCE).unwrap() {
            Event::Started { at } => Some((recorder, events, at)),
            Event::Failed(message) if message == MISSING => {
                println!("skipped: this computer has no Media Foundation");
                None
            }
            event => panic!("{event:?} before the start"),
        }
    }

    /// Waits until this many more pictures were taken, however long this computer needs for them.
    /// Those of GitHub need several times as long as others.
    fn wait_for_pictures(recorder: &Recorder, count: usize) {
        let mut last = recorder.picture().expect("the first picture was taken");
        for _ in 0..count {
            let start = Instant::now();
            last = loop {
                let picture = recorder.picture().unwrap();
                if !Arc::ptr_eq(&picture, &last) {
                    break picture;
                }
                assert!(start.elapsed() < PATIENCE, "no more pictures");
                thread::sleep(Duration::from_millis(1));
            };
        }
    }

    /// The recorder ends its thread, and with it the channel, after the last event.
    fn has_ended(events: &Receiver<Event>) -> bool {
        events.recv_timeout(PATIENCE) == Err(RecvTimeoutError::Disconnected)
    }

    #[test]
    fn a_window_becomes_a_video() {
        let window = open_window();
        let Some((recorder, events, started)) = start(&window) else {
            return;
        };
        let picture = recorder.picture().expect("the first picture was taken");
        assert_eq!((picture.width, picture.height), (450, 450));
        wait_for_pictures(&recorder, 30);
        recorder.press();
        let next = || events.recv_timeout(PATIENCE).unwrap();
        let Event::Searching { until } = next() else {
            panic!("no search")
        };
        let length = until - started;
        assert!(
            (2_100..=25_000).contains(&length),
            "it ends after {length} ms"
        );
        assert_eq!(next(), Event::Saving);
        let Event::Finished(video) = next() else {
            panic!("no video")
        };
        assert!(has_ended(&events));

        let stored = player::stored(&video);
        assert!(stored[0].time == 0 && stored[0].is_key);
        let end = |picture: &Stored| picture.time + picture.duration;
        assert!(stored.windows(2).all(|pair| end(&pair[0]) == pair[1].time));
        let seconds = end(stored.last().unwrap()) as f64 / 1e7;
        // The loop leaves out the first few pictures, but at least 24 always remain.
        let longest = length as f64 / 1e3;
        assert!((0.7..longest).contains(&seconds), "{seconds} seconds");

        let shown = player::shown(&video);
        assert_eq!(shown.len(), stored.len());
        let color = &shown[0].pixels[..4];
        let is = |expected: [u8; 4]| color.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 8);
        assert!(is(BACKGROUND) || is(BAR), "{color:?}");
    }

    /// The whole portrait has one color for a while, for example because the game fades out.
    #[test]
    fn a_recording_goes_on_while_the_game_is_blank() {
        let start_time = Instant::now();
        let window = TestWindow::open("Test", 640, 480, move |painter| {
            let area = |x, width| Rect {
                x,
                y: 0,
                width,
                height: painter.height,
            };
            painter.fill(area(0, painter.width), BACKGROUND);
            if start_time.elapsed().as_millis() % 1_000 < 500 {
                painter.fill(area(painter.width / 2 - 60, 120), BAR);
            }
        });
        let Some((recorder, events, _)) = start(&window) else {
            return;
        };
        wait_for_pictures(&recorder, 40);
        recorder.press();
        let video = events.iter().find_map(|event| match event {
            Event::Finished(video) => Some(video),
            Event::Failed(problem) => panic!("{problem}"),
            _ => None,
        });
        let shown = player::shown(&video.expect("a video"));
        let middle = (450 * 225 + 225) * 4;
        let count = |expected: [u8; 4]| {
            let is = |picture: &&Frame| {
                let color = &picture.pixels[middle..middle + 4];
                color.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 12)
            };
            shown.iter().filter(is).count()
        };
        let (bars, blank) = (count(BAR), count(BACKGROUND));
        assert!(bars > 5 && blank > 5, "{bars} with the bar, {blank} blank");
    }

    #[test]
    fn a_changed_window_ends_the_recording() {
        let window = open_window();
        let Some((_recorder, events, _)) = start(&window) else {
            return;
        };
        window.resize(700, 500);
        let expected = Event::Failed("CK3 capture resolution changed.".into());
        assert_eq!(events.recv_timeout(PATIENCE), Ok(expected));
        assert!(has_ended(&events));
    }

    #[test]
    fn a_dropped_recorder_is_silent() {
        let window = open_window();
        let Some((recorder, events, _)) = start(&window) else {
            return;
        };
        recorder.press();
        drop(recorder);
        // The press may have been noticed before.
        let left: Vec<Event> = events.iter().collect();
        assert!(
            !left
                .iter()
                .any(|event| matches!(event, Event::Finished(_) | Event::Failed(_)))
        );
    }
}
