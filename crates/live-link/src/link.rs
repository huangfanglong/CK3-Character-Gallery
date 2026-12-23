//! The handle that the app holds, and the thread behind it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::{Applied, Game, Import, Target};

const TURNED_OFF: &str = "Live Game Link is turned off.";
const READ_INTERRUPTED: &str =
    "Live Game Link was interrupted before the action completed. Retry the live-game action.";
const WRITE_INTERRUPTED: &str = "Live Game Link was interrupted during a write. Check the character in CK3 before saving; the final DNA state is unconfirmed.";
const MAX_MESSAGE: usize = 600;

/// How long dropping the link waits for a change of DNA that has begun.
const PATIENCE: Duration = Duration::from_secs(10);

type Job = Box<dyn FnOnce(&mut Engine) + Send>;
type CreateEngine = Arc<dyn Fn() -> Engine + Send + Sync>;

/// The connection to the running game. It starts turned off, and nothing touches the game before
/// it is turned on.
///
/// One thread carries out all requests strictly in the order in which they were made. Each request
/// calls its `reply` exactly once and on that thread. An error is a message for the user.
///
/// Dropping the link turns it off and waits for the thread, but not longer than ten seconds. This is
/// quick unless a change of DNA has begun, which is always finished and checked first. So drop it
/// before the app exits, and never let a reply wait for the thread that drops it.
pub struct LiveLink {
    /// Raised to end the requests that were made while the link was on. `None` while it is off.
    stop: Mutex<Option<Arc<AtomicBool>>>,
    create_engine: CreateEngine,
    /// Without this, the worker ends after the last request.
    jobs: Option<Sender<Job>>,
    worker: JoinHandle<()>,
    patience: Duration,
}

fn start_worker(create_engine: CreateEngine) -> (Option<Sender<Job>>, JoinHandle<()>) {
    let (jobs, received) = channel::<Job>();
    let work = move || {
        let mut engine = create_engine();
        for job in received {
            job(&mut engine);
        }
    };
    let worker = thread::Builder::new()
        .name("live-link".to_owned())
        .spawn(work);
    (Some(jobs), worker.expect("Windows can start a thread"))
}

impl LiveLink {
    /// `cache_file` keeps what was found out about the installed build of CK3, which takes long.
    pub fn new(cache_file: PathBuf) -> Self {
        Self::start(move || Engine::new(cache_file.clone()))
    }

    fn start(create_engine: impl Fn() -> Engine + Send + Sync + 'static) -> Self {
        let create_engine: CreateEngine = Arc::new(create_engine);
        let (jobs, worker) = start_worker(create_engine.clone());
        Self {
            stop: Mutex::default(),
            create_engine,
            jobs,
            worker,
            patience: PATIENCE,
        }
    }

    /// Goes on with a new thread, for when the game does not let the old one go on. Requests that
    /// are not answered yet end like after turning the link off, whenever that is possible.
    pub fn restart(&mut self) {
        let was_on = self.stop().is_some();
        self.set_enabled(false);
        (self.jobs, self.worker) = start_worker(self.create_engine.clone());
        self.set_enabled(was_on);
    }

    /// Turns the link on or off. Turning it off ends a running search soon, answers every waiting
    /// request with an error, and forgets the game and what could be undone. Only a change of DNA
    /// that has already begun is still finished and answered with its real result.
    pub fn set_enabled(&self, enabled: bool) {
        let mut stop = self.stop();
        if enabled {
            stop.get_or_insert_default();
        } else if let Some(stop) = stop.take() {
            stop.store(true, Ordering::Relaxed);
            self.send(Box::new(Engine::reset));
        }
    }

    /// Finds the character whose window is open. Call it about once a second while CK3 is in front,
    /// but not before the last reply came. After a failure it pauses before it searches again. Pass
    /// `resumed` the first time after CK3 came back to the front, which ends those pauses.
    pub fn detect(
        &self,
        game: Game,
        resumed: bool,
        reply: impl FnOnce(Result<Target, String>) + Send + 'static,
    ) {
        let action = move |engine: &mut Engine, stop: &_| engine.detect(&game, resumed, stop);
        self.request(action, READ_INTERRUPTED, reply);
    }

    /// Reads the DNA of the open character. An earlier change can no longer be undone afterwards.
    pub fn import(&self, game: Game, reply: impl FnOnce(Result<Import, String>) + Send + 'static) {
        let action = move |engine: &mut Engine, stop: &_| engine.import(&game, stop);
        self.request(action, READ_INTERRUPTED, reply);
    }

    /// Changes the DNA of the open character to `dna`, which is persistent or Base64 text.
    pub fn apply(
        &self,
        game: Game,
        dna: String,
        reply: impl FnOnce(Result<Applied, String>) + Send + 'static,
    ) {
        let action = move |engine: &mut Engine, stop: &_| engine.apply(&game, &dna, stop);
        self.request(action, WRITE_INTERRUPTED, reply);
    }

    /// Restores the DNA from before the last [`apply`](Self::apply), if the same character is still
    /// open and nothing else has changed its DNA.
    pub fn undo(&self, game: Game, reply: impl FnOnce(Result<Target, String>) + Send + 'static) {
        let action = move |engine: &mut Engine, stop: &_| engine.undo(&game, stop);
        self.request(action, WRITE_INTERRUPTED, reply);
    }

    /// `interrupted` is the message for a request that ends because of a bug in this crate.
    fn request<T: 'static>(
        &self,
        action: impl FnOnce(&mut Engine, &AtomicBool) -> Result<T> + Send + 'static,
        interrupted: &'static str,
        reply: impl FnOnce(Result<T, String>) + Send + 'static,
    ) {
        let stop = self.stop().clone();
        self.send(Box::new(move |engine| {
            let result = match stop {
                None => Err(TURNED_OFF.into()),
                Some(stop) if stop.load(Ordering::Relaxed) => Err(Error::Stopped),
                Some(stop) => {
                    let action = AssertUnwindSafe(|| action(engine, &stop));
                    catch_unwind(action).unwrap_or_else(|_| {
                        engine.reset();
                        Err(interrupted.into())
                    })
                }
            };
            let message = |error: Error| error.to_string().chars().take(MAX_MESSAGE).collect();
            reply(result.map_err(message));
        }));
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            // The thread only ends early if a reply panicked. Then nothing can be answered.
            let _ = jobs.send(job);
        }
    }

    fn stop(&self) -> MutexGuard<'_, Option<Arc<AtomicBool>>> {
        self.stop.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for LiveLink {
    fn drop(&mut self) {
        self.set_enabled(false);
        self.jobs = None;
        // A reply can own the link. Its thread cannot wait for itself.
        let is_worker = self.worker.thread().id() == thread::current().id();
        let start = Instant::now();
        while !is_worker && !self.worker.is_finished() && start.elapsed() < self.patience {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;
    use std::time::Duration;

    use super::*;
    use crate::process::Access;
    use crate::simulation::{Event, STATICS, Simulation};

    /// Much longer than any answer takes.
    const PATIENCE: Duration = Duration::from_secs(20);
    const WAS_TURNED_OFF: &str = "Live Game Link was turned off.";

    fn link(simulation: &Simulation) -> LiveLink {
        LiveLink::start(simulation.engines())
    }

    /// A link that is stuck in its first request until the sender is used or dropped.
    fn stuck_link(
        simulation: &Simulation,
    ) -> (LiveLink, Receiver<Result<Target, String>>, Sender<()>) {
        let (go_on, may_go_on) = channel::<()>();
        let (begun, has_begun) = channel();
        let first = Mutex::new(Some((may_go_on, begun)));
        let engines = simulation.engines();
        let link = LiveLink::start(move || match first.lock().unwrap().take() {
            Some((may_go_on, begun)) => {
                let open = move |_: &Game, _| {
                    begun.send(()).unwrap();
                    let _ = may_go_on.recv();
                    Err(Error::Stopped)
                };
                Engine::with(Box::new(open), Arc::new(|| 0), Vec::new(), PathBuf::new())
            }
            None => engines(),
        });
        link.set_enabled(true);
        let answer = ask(|reply| link.detect(simulation.game.clone(), false, reply));
        has_begun.recv_timeout(PATIENCE).unwrap();
        (link, answer, go_on)
    }

    /// Makes a request and returns where its answer arrives.
    fn ask<T: Send + 'static>(
        request: impl FnOnce(Box<dyn FnOnce(Result<T, String>) + Send>),
    ) -> Receiver<Result<T, String>> {
        let (sender, answer) = channel();
        request(Box::new(move |result| {
            assert_eq!(thread::current().name(), Some("live-link"));
            sender.send(result).unwrap();
        }));
        answer
    }

    fn wait<T>(answer: &Receiver<Result<T, String>>) -> Result<T, String> {
        answer
            .recv_timeout(PATIENCE)
            .expect("every request is answered")
    }

    fn changed_dna(link: &LiveLink, game: &Game) -> String {
        let imported = wait(&ask(|reply| link.import(game.clone(), reply))).unwrap();
        imported.dna.replace(
            "gene_shape_0={ \"shape_pos\" 103",
            "gene_shape_0={ \"shape_pos\" 211",
        )
    }

    /// Lets the next write take as long as the test needs. The first receiver tells that the write
    /// has begun, and the sender lets it go on.
    fn hold_write(simulation: &Simulation) -> (Receiver<()>, Sender<()>) {
        let (begun, has_begun) = channel();
        let (go_on, may_go_on) = channel();
        let mut is_first = true;
        simulation.on_event(move |_, event| {
            if event == Event::Written && std::mem::take(&mut is_first) {
                begun.send(()).unwrap();
                may_go_on.recv_timeout(PATIENCE).unwrap();
            }
        });
        (has_begun, go_on)
    }

    #[test]
    fn touches_the_game_only_while_it_is_on() {
        let simulation = Simulation::new();
        let game = &simulation.game;
        let link = link(&simulation);
        let answer = ask(|reply| link.detect(game.clone(), true, reply));
        assert_eq!(wait(&answer).unwrap_err(), "Live Game Link is turned off.");
        link.set_enabled(true);
        link.set_enabled(true);
        assert!(
            simulation.state().opened.is_empty(),
            "turning it on is not yet a request"
        );
        assert!(wait(&ask(|reply| link.detect(game.clone(), false, reply))).is_ok());
        link.set_enabled(false);
        let answer = ask(|reply| link.undo(game.clone(), reply));
        assert_eq!(wait(&answer).unwrap_err(), "Live Game Link is turned off.");
    }

    #[test]
    fn returning_to_the_game_ends_the_pauses() {
        let simulation = Simulation::new();
        simulation.lose_mod();
        let link = link(&simulation);
        link.set_enabled(true);
        for (resumed, setups) in [(false, 1), (false, 1), (true, 2)] {
            let game = simulation.game.clone();
            let refused = wait(&ask(|reply| link.detect(game, resumed, reply))).unwrap_err();
            assert!(refused.contains("“lost.mod” was not found"));
            assert_eq!(simulation.state().setups(), setups);
        }
    }

    #[test]
    fn answers_in_the_order_of_the_requests() {
        let simulation = Simulation::new();
        let game = &simulation.game;
        let link = link(&simulation);
        link.set_enabled(true);
        let dna = changed_dna(&link, game);
        let (sender, answers) = channel();
        let reply = |name: &'static str| {
            let sender = sender.clone();
            move |is_ok| sender.send((name, is_ok)).unwrap()
        };
        let (detect, apply) = (reply("detect"), reply("apply"));
        let (undo, again, import) = (reply("undo"), reply("undo again"), reply("import"));
        link.detect(game.clone(), false, move |result| detect(result.is_ok()));
        link.apply(game.clone(), dna, move |result| apply(result.is_ok()));
        link.undo(game.clone(), move |result| undo(result.is_ok()));
        link.undo(game.clone(), move |result| again(result.is_ok()));
        link.import(game.clone(), move |result| import(result.is_ok()));
        drop(sender);
        let answers: Vec<_> = answers.iter().collect();
        let expected = [
            ("detect", true),
            ("apply", true),
            ("undo", true),
            ("undo again", false),
            ("import", true),
        ];
        assert_eq!(answers, expected);
    }

    #[test]
    fn turning_off_or_dropping_ends_a_long_search() {
        for drops_link in [false, true] {
            let simulation = Simulation::new();
            for variable in STATICS {
                simulation.state().put_word(variable, 0);
            }
            simulation.state().endless_heap = true;
            let (begun, has_begun) = channel();
            simulation.on_event(move |_, event| {
                if event == Event::Searched {
                    let _ = begun.send(());
                }
            });
            let game = &simulation.game;
            let link = link(&simulation);
            link.set_enabled(true);
            let searching = ask(|reply| link.detect(game.clone(), false, reply));
            let waiting = ask(|reply| link.import(game.clone(), reply));
            has_begun.recv_timeout(PATIENCE).unwrap();
            if drops_link {
                drop(link);
            } else {
                link.set_enabled(false);
            }
            assert_eq!(wait(&searching).unwrap_err(), WAS_TURNED_OFF);
            assert_eq!(wait(&waiting).unwrap_err(), WAS_TURNED_OFF);
            assert_eq!(simulation.state().open_handles, 0);
        }
    }

    #[test]
    fn turning_it_on_again_is_a_fresh_start() {
        let simulation = Simulation::new();
        let game = &simulation.game;
        let link = link(&simulation);
        link.set_enabled(true);
        let dna = changed_dna(&link, game);
        assert!(wait(&ask(|reply| link.apply(game.clone(), dna, reply))).is_ok());
        assert_eq!(simulation.state().setups(), 1);
        link.set_enabled(false);
        link.set_enabled(true);
        let undone = wait(&ask(|reply| link.undo(game.clone(), reply)));
        assert_eq!(undone.unwrap_err(), "The guarded undo window has expired.");
        assert!(wait(&ask(|reply| link.detect(game.clone(), false, reply))).is_ok());
        assert_eq!(simulation.state().setups(), 2);
    }

    #[test]
    fn finishes_a_write_that_has_begun() {
        for drops_link in [false, true] {
            let simulation = Simulation::new();
            let game = &simulation.game;
            let link = link(&simulation);
            link.set_enabled(true);
            let dna = changed_dna(&link, game);
            let (has_begun, go_on) = hold_write(&simulation);
            let writing = ask(|reply| link.apply(game.clone(), dna, reply));
            let waiting = ask(|reply| link.undo(game.clone(), reply));
            has_begun.recv_timeout(PATIENCE).unwrap();
            link.set_enabled(false);
            assert!(writing.try_recv().is_err(), "the write is not over yet");
            let game_goes_on = thread::spawn(move || {
                thread::sleep(Duration::from_millis(100));
                go_on.send(()).unwrap();
            });
            let answer = if drops_link {
                drop(link);
                writing.try_recv().expect("dropping waits for the write")
            } else {
                wait(&writing)
            };
            assert_eq!(answer.unwrap().target.name, "Aella");
            assert_eq!(wait(&waiting).unwrap_err(), WAS_TURNED_OFF);
            game_goes_on.join().unwrap();
            assert_eq!(simulation.state().dna()[3 * 4 + 1], 211);
            assert_eq!(simulation.state().writes.len(), 1);
        }
    }

    #[test]
    fn a_game_that_never_answers_is_left_behind() {
        let simulation = Simulation::new();
        let (mut link, stuck, go_on) = stuck_link(&simulation);
        let waiting = ask(|reply| link.detect(simulation.game.clone(), false, reply));
        link.restart();
        let answer = ask(|reply| link.detect(simulation.game.clone(), false, reply));
        assert_eq!(wait(&answer).unwrap().name, "Aella");
        assert!(stuck.try_recv().is_err() && waiting.try_recv().is_err());
        drop(go_on);
        assert_eq!(wait(&stuck).unwrap_err(), WAS_TURNED_OFF);
        assert_eq!(wait(&waiting).unwrap_err(), WAS_TURNED_OFF);

        link.set_enabled(false);
        link.restart();
        let answer = ask(|reply| link.detect(simulation.game.clone(), false, reply));
        assert_eq!(wait(&answer).unwrap_err(), "Live Game Link is turned off.");
    }

    #[test]
    fn dropping_does_not_wait_forever() {
        let simulation = Simulation::new();
        let (mut link, stuck, _go_on) = stuck_link(&simulation);
        link.patience = Duration::from_millis(50);
        drop(link);
        assert!(stuck.try_recv().is_err(), "it was not answered yet");
    }

    #[test]
    fn answers_even_after_a_bug() {
        let simulation = Simulation::new();
        let game = &simulation.game;
        let link = link(&simulation);
        link.set_enabled(true);
        let dna = changed_dna(&link, game);
        for access in [Access::Read, Access::Write] {
            simulation.on_event(move |_, event| {
                assert_ne!(event, Event::Opened(access), "a bug that this test wants");
            });
            let refused = if access == Access::Read {
                wait(&ask(|reply| link.import(game.clone(), reply))).unwrap_err()
            } else {
                wait(&ask(|reply| link.apply(game.clone(), dna.clone(), reply))).unwrap_err()
            };
            let expected = if access == Access::Read {
                READ_INTERRUPTED
            } else {
                WRITE_INTERRUPTED
            };
            assert_eq!(refused, expected);
            assert!(wait(&ask(|reply| link.detect(game.clone(), false, reply))).is_ok());
        }
    }

    #[test]
    fn a_reply_can_own_the_link() {
        let simulation = Simulation::new();
        let link = Arc::new(link(&simulation));
        let (dropped, is_dropped) = channel();
        let owned = link.clone();
        let answer = ask(|reply| {
            link.detect(simulation.game.clone(), false, move |result| {
                is_dropped.recv_timeout(PATIENCE).unwrap();
                drop(owned);
                reply(result);
            });
        });
        drop(link);
        dropped.send(()).unwrap();
        assert!(wait(&answer).is_err());
    }
}
