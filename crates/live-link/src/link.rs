//! The handle that the app holds, and the thread behind it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, TryLockError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::process::{Pulse, Stop, lock};
use crate::{Applied, Game, Import, Target};

const TURNED_OFF: &str = "Live Game Link is turned off.";
const READ_INTERRUPTED: &str =
    "Live Game Link was interrupted before the action completed. Retry the live-game action.";
const WRITE_INTERRUPTED: &str = "Live Game Link was interrupted during a write. Check the character in CK3 before saving; the final DNA state is unconfirmed.";
const WRITE_UNCONFIRMED: &str = "CK3 stopped responding during a write. Check the character in CK3 before saving; the final DNA state is unconfirmed.";
const MAX_MESSAGE: usize = 600;

/// How long a request may take once it has begun. The search for the open character may take longer.
/// It begins with the setup, which reads a lot from the disk, and nobody waits for it.
const LIMIT: Duration = Duration::from_secs(90);
const SEARCH_LIMIT: Duration = Duration::from_secs(600);

/// A request that has not even looked for its end for so long is stuck in a call to Windows. All
/// longer work looks for it in between.
const SILENCE: Duration = Duration::from_secs(60);

/// How long dropping the link waits for a change of DNA that has begun.
const PATIENCE: Duration = Duration::from_secs(10);

type Job = Box<dyn FnOnce(&mut Engine) + Send>;
type CreateEngine = Arc<dyn Fn() -> Engine + Send + Sync>;

/// The connection to the running game. It starts turned off, and nothing touches the game before
/// it is turned on.
///
/// One thread carries out all requests strictly in the order in which they were made. Each request
/// calls its `reply` exactly once and on that thread. An error is a message for the user. A request
/// ends with one if it takes too long, but never while it changes DNA.
///
/// Dropping the link turns it off and waits for the thread, but not longer than ten seconds. This is
/// quick unless a change of DNA has begun, which is always finished and checked first. So drop it
/// before the app exits, and never let a reply wait for the thread that drops it.
pub struct LiveLink {
    /// Raised to end the requests that were made while the link was on. `None` while it is off.
    turned_off: Mutex<Option<Arc<AtomicBool>>>,
    /// Raised to end the last search for the open character.
    gives_way: Mutex<Arc<AtomicBool>>,
    create_engine: CreateEngine,
    /// Locked while the game is changed, also by a thread that was left behind.
    changes: Arc<Mutex<()>>,
    worker: Worker,
    limit: Duration,
    search_limit: Duration,
    silence: Duration,
    patience: Duration,
}

struct Worker {
    /// Without this, the thread ends after the last request.
    jobs: Option<Sender<Job>>,
    thread: JoinHandle<()>,
    pulse: Arc<Pulse>,
}

impl Worker {
    fn start(create_engine: CreateEngine, changes: Arc<Mutex<()>>) -> Self {
        let (jobs, received) = channel::<Job>();
        let work = move || {
            let mut engine = create_engine();
            engine.changes = changes;
            for job in received {
                job(&mut engine);
            }
        };
        let thread = thread::Builder::new().name("live-link".to_owned());
        Self {
            jobs: Some(jobs),
            thread: thread.spawn(work).expect("Windows can start a thread"),
            pulse: Arc::default(),
        }
    }
}

impl LiveLink {
    /// `cache_file` keeps what was found out about the installed build of CK3, which takes long.
    pub fn new(cache_file: PathBuf) -> Self {
        Self::start(move || Engine::new(cache_file.clone()))
    }

    fn start(create_engine: impl Fn() -> Engine + Send + Sync + 'static) -> Self {
        let create_engine: CreateEngine = Arc::new(create_engine);
        let changes = Arc::default();
        Self {
            worker: Worker::start(create_engine.clone(), Arc::clone(&changes)),
            turned_off: Mutex::default(),
            gives_way: Mutex::default(),
            create_engine,
            changes,
            limit: LIMIT,
            search_limit: SEARCH_LIMIT,
            silence: SILENCE,
            patience: PATIENCE,
        }
    }

    /// Goes on with a new thread if the old one has ended, or is stuck because a call to Windows
    /// does not come back. Call this about once a second while an answer is missing.
    ///
    /// Requests that were not answered yet are answered late or never. The result is what the user
    /// has to know about the one that got stuck. If it was changing DNA, the next import or change
    /// waits until that is over.
    pub fn leave_stuck_thread(&mut self) -> Option<&'static str> {
        let (silence, problem) = self.worker.pulse.silence()?;
        if silence <= self.silence && !self.worker.thread.is_finished() {
            return None;
        }
        let was_on = lock(&self.turned_off).is_some();
        self.set_enabled(false);
        // From here on the old thread begins no change any more.
        let is_changing = self.is_changing();
        self.worker = Worker::start(self.create_engine.clone(), self.changes.clone());
        self.set_enabled(was_on);
        Some(if is_changing {
            WRITE_UNCONFIRMED
        } else {
            problem
        })
    }

    fn is_changing(&self) -> bool {
        matches!(self.changes.try_lock(), Err(TryLockError::WouldBlock))
    }

    /// Turns the link on or off. Turning it off ends a running search soon, answers every waiting
    /// request with an error, and forgets the game and what could be undone. Only a change of DNA
    /// that has already begun is still finished and answered with its real result.
    pub fn set_enabled(&self, enabled: bool) {
        let mut turned_off = lock(&self.turned_off);
        if enabled {
            turned_off.get_or_insert_default();
        } else if let Some(turned_off) = turned_off.take() {
            turned_off.store(true, Ordering::Relaxed);
            self.send(Box::new(Engine::reset));
        }
    }

    /// Finds the character whose window is open. Call it about once a second while CK3 is in front,
    /// but not before the last reply came. After a failure it pauses before it searches again. Pass
    /// `resumed` the first time after CK3 came back to the front, which ends those pauses.
    ///
    /// Every later request ends this early. The error says nothing about the character then.
    pub fn detect(
        &self,
        game: Game,
        resumed: bool,
        reply: impl FnOnce(Result<Target, String>) + Send + 'static,
    ) {
        let gives_way = Arc::default();
        self.end_search();
        *lock(&self.gives_way) = Arc::clone(&gives_way);
        let action = move |engine: &mut Engine, stop: &_| engine.detect(&game, resumed, stop);
        self.request(
            gives_way,
            self.search_limit,
            action,
            READ_INTERRUPTED,
            reply,
        );
    }

    /// Reads the DNA of the open character. An earlier change can no longer be undone afterwards.
    pub fn import(&self, game: Game, reply: impl FnOnce(Result<Import, String>) + Send + 'static) {
        let action = move |engine: &mut Engine, stop: &_| engine.import(&game, stop);
        self.act(action, READ_INTERRUPTED, reply);
    }

    /// Changes the DNA of the open character to `dna`, which is persistent or Base64 text.
    pub fn apply(
        &self,
        game: Game,
        dna: String,
        reply: impl FnOnce(Result<Applied, String>) + Send + 'static,
    ) {
        let action = move |engine: &mut Engine, stop: &_| engine.apply(&game, &dna, stop);
        self.act(action, WRITE_INTERRUPTED, reply);
    }

    /// Restores the DNA from before the last [`apply`](Self::apply), if the same character is still
    /// open and nothing else has changed its DNA.
    pub fn undo(&self, game: Game, reply: impl FnOnce(Result<Target, String>) + Send + 'static) {
        let action = move |engine: &mut Engine, stop: &_| engine.undo(&game, stop);
        self.act(action, WRITE_INTERRUPTED, reply);
    }

    /// The user waits for an action, but not for the search that runs all the time. An action finds
    /// the character itself.
    fn act<T: 'static>(
        &self,
        action: impl FnOnce(&mut Engine, &Stop) -> Result<T> + Send + 'static,
        interrupted: &'static str,
        reply: impl FnOnce(Result<T, String>) + Send + 'static,
    ) {
        self.end_search();
        self.request(Arc::default(), self.limit, action, interrupted, reply);
    }

    fn end_search(&self) {
        lock(&self.gives_way).store(true, Ordering::Relaxed);
    }

    /// `interrupted` is the message for a request that ends because of a bug.
    fn request<T: 'static>(
        &self,
        gives_way: Arc<AtomicBool>,
        limit: Duration,
        action: impl FnOnce(&mut Engine, &Stop) -> Result<T> + Send + 'static,
        interrupted: &'static str,
        reply: impl FnOnce(Result<T, String>) + Send + 'static,
    ) {
        let turned_off = lock(&self.turned_off).clone();
        let pulse = self.worker.pulse.clone();
        pulse.request_made();
        self.send(Box::new(move |engine| {
            let result = match turned_off {
                None => Err(TURNED_OFF.into()),
                Some(turned_off) => {
                    // Its time begins now, however long it had to wait for others.
                    let stop = Stop {
                        turned_off,
                        gives_way,
                        deadline: Some(Instant::now() + limit),
                        pulse: pulse.clone(),
                    };
                    let action = AssertUnwindSafe(|| {
                        stop.check()?;
                        action(engine, &stop)
                    });
                    catch_unwind(action).unwrap_or_else(|_| {
                        engine.reset();
                        Err(interrupted.into())
                    })
                }
            };
            let message = |error: Error| error.to_string().chars().take(MAX_MESSAGE).collect();
            pulse.request_done(interrupted);
            reply(result.map_err(message));
            pulse.request_answered();
        }));
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.worker.jobs {
            // The thread only ends early if a reply panicked, which `leave_stuck_thread` notices.
            let _ = jobs.send(job);
        }
    }
}

impl Drop for LiveLink {
    fn drop(&mut self) {
        self.set_enabled(false);
        self.worker.jobs = None;
        // A reply can own the link. Its thread cannot wait for itself.
        let is_worker = self.worker.thread.thread().id() == thread::current().id();
        let start = Instant::now();
        while !is_worker
            && (!self.worker.thread.is_finished() || self.is_changing())
            && start.elapsed() < self.patience
        {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;
    use std::time::Duration;

    use super::*;
    use crate::process::{Access, TOO_LATE};
    use crate::simulation::{Event, STATICS, Simulation};

    /// Much longer than any answer takes.
    const PATIENCE: Duration = Duration::from_secs(20);
    const MOMENT: Duration = Duration::from_millis(50);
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
                    let _ = (begun.send(()), may_go_on.recv());
                    Err("It goes on.".into())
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
        let (import, apply) = (reply("import"), reply("apply"));
        let (undo, again, detect) = (reply("undo"), reply("undo again"), reply("detect"));
        link.import(game.clone(), move |result| import(result.is_ok()));
        link.apply(game.clone(), dna, move |result| apply(result.is_ok()));
        link.undo(game.clone(), move |result| undo(result.is_ok()));
        link.undo(game.clone(), move |result| again(result.is_ok()));
        link.detect(game.clone(), false, move |result| detect(result.is_ok()));
        drop(sender);
        let answers: Vec<_> = answers.iter().collect();
        let expected = [
            ("import", true),
            ("apply", true),
            ("undo", true),
            ("undo again", false),
            ("detect", true),
        ];
        assert_eq!(answers, expected);
    }

    #[test]
    fn turning_off_or_dropping_ends_a_long_search() {
        for drops_link in [false, true] {
            let simulation = Simulation::new();
            let has_begun = endless_search(&simulation);
            let game = &simulation.game;
            let link = link(&simulation);
            link.set_enabled(true);
            let searching = ask(|reply| link.import(game.clone(), reply));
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
            let (has_begun, go_on) = simulation.hold_write();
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

    /// Lets the search for the open character go on forever.
    fn endless_search(simulation: &Simulation) -> Receiver<()> {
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
        has_begun
    }

    /// Lets the poll search forever. Before it begins with that, it has to wait.
    fn searching_forever(
        link: &LiveLink,
        simulation: &Simulation,
    ) -> Receiver<Result<Target, String>> {
        let has_begun = endless_search(simulation);
        let detect = || ask(|reply| link.detect(simulation.game.clone(), true, reply));
        assert!(wait(&detect()).unwrap_err().contains("waiting to retry"));
        simulation.pass_seconds(30);
        let searching = detect();
        has_begun.recv_timeout(PATIENCE).unwrap();
        searching
    }

    #[test]
    fn an_action_does_not_wait_for_the_search() {
        let simulation = Simulation::new();
        let game = &simulation.game;
        let link = link(&simulation);
        link.set_enabled(true);
        let dna = changed_dna(&link, game);
        let statics = STATICS.map(|variable| simulation.state().word(variable));
        type Action<'a> = Box<dyn Fn() -> Result<(), String> + 'a>;
        let import = || wait(&ask(|reply| link.import(game.clone(), reply))).map(drop);
        let apply = || wait(&ask(|reply| link.apply(game.clone(), dna.clone(), reply))).map(drop);
        let undo = || wait(&ask(|reply| link.undo(game.clone(), reply))).map(drop);
        // By the time the poll searches, nothing can be undone any more.
        let expired = Err("The guarded undo window has expired.".to_owned());
        let actions: [(Action, _); 3] = [
            (Box::new(import), Ok(())),
            (Box::new(apply), Ok(())),
            (Box::new(undo), expired),
        ];
        for (action, expected) in actions {
            let searching = searching_forever(&link, &simulation);
            for (variable, object) in STATICS.into_iter().zip(statics) {
                simulation.state().put_word(variable, object);
            }
            assert_eq!(action(), expected);
            assert!(
                searching.try_recv().unwrap().is_err(),
                "it was answered first"
            );
        }
    }

    #[test]
    fn a_new_search_ends_an_older_one() {
        let simulation = Simulation::new();
        let game = &simulation.game;
        let link = link(&simulation);
        link.set_enabled(true);
        let older = searching_forever(&link, &simulation);
        let newer = ask(|reply| link.detect(game.clone(), false, reply));
        assert!(wait(&older).is_err());
        assert!(newer.try_recv().is_err(), "it goes on");
        drop(link);
        assert_eq!(wait(&newer).unwrap_err(), WAS_TURNED_OFF);
    }

    #[test]
    fn the_time_for_an_action_begins_with_it() {
        let simulation = Simulation::new();
        let (mut link, stuck, go_on) = stuck_link(&simulation);
        link.limit = Duration::from_secs(1);
        let imported = ask(|reply| link.import(simulation.game.clone(), reply));
        thread::sleep(link.limit + MOMENT);
        assert!(link.leave_stuck_thread().is_none(), "it can still go on");
        drop(go_on);
        assert!(wait(&stuck).is_err());
        assert_eq!(wait(&imported).unwrap_err(), "It goes on.");
    }

    #[test]
    fn a_request_that_takes_too_long_changes_nothing() {
        let simulation = Simulation::new();
        let game = &simulation.game;
        let mut link = link(&simulation);
        link.set_enabled(true);
        let dna = changed_dna(&link, game);
        link.set_enabled(false);
        link.set_enabled(true);
        (link.limit, link.search_limit) = (MOMENT, MOMENT);
        let _has_begun = endless_search(&simulation);
        let applied = wait(&ask(|reply| link.apply(game.clone(), dna, reply)));
        assert_eq!(applied.unwrap_err(), TOO_LATE);
        assert!(simulation.state().writes.is_empty());
        let found = wait(&searching_forever(&link, &simulation));
        assert_eq!(found.unwrap_err(), TOO_LATE);
        assert!(link.leave_stuck_thread().is_none(), "it is not stuck");
    }

    #[test]
    fn a_thread_that_is_stuck_is_left_behind() {
        let simulation = Simulation::new();
        let (mut link, stuck, go_on) = stuck_link(&simulation);
        let waiting = ask(|reply| link.detect(simulation.game.clone(), false, reply));
        assert_eq!(link.leave_stuck_thread(), None, "it may only be slow");
        link.silence = MOMENT;
        thread::sleep(MOMENT * 2);
        assert_eq!(link.leave_stuck_thread(), Some(TOO_LATE));
        assert_eq!(link.leave_stuck_thread(), None, "the new one is not stuck");
        let answer = ask(|reply| link.detect(simulation.game.clone(), false, reply));
        assert_eq!(wait(&answer).unwrap().name, "Aella");
        assert!(stuck.try_recv().is_err() && waiting.try_recv().is_err());
        drop(go_on);
        assert!(wait(&stuck).is_err());
        assert_eq!(wait(&waiting).unwrap_err(), WAS_TURNED_OFF);
    }

    /// Waits until the link notices that its thread does not go on.
    fn leave_thread(link: &mut LiveLink) -> &'static str {
        let start = Instant::now();
        loop {
            if let Some(problem) = link.leave_stuck_thread() {
                return problem;
            }
            assert!(start.elapsed() < PATIENCE, "it is not noticed");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_thread_that_never_begins_is_left_behind() {
        let simulation = Simulation::new();
        let game = &simulation.game;
        let (go_on, may_go_on) = channel::<()>();
        let (first, engines) = (Mutex::new(Some(may_go_on)), simulation.engines());
        let mut link = LiveLink::start(move || {
            let held = first.lock().unwrap().take();
            if let Some(may_go_on) = held {
                let _ = may_go_on.recv();
            }
            engines()
        });
        link.set_enabled(true);
        link.silence = MOMENT;
        thread::sleep(MOMENT * 2);
        assert_eq!(link.leave_stuck_thread(), None, "it has nothing to do");
        let waiting = ask(|reply| link.import(game.clone(), reply));
        assert_eq!(leave_thread(&mut link), TOO_LATE);
        link.silence = SILENCE;
        assert!(wait(&ask(|reply| link.import(game.clone(), reply))).is_ok());
        drop(go_on);
        assert_eq!(wait(&waiting).unwrap_err(), WAS_TURNED_OFF);
    }

    #[test]
    fn a_thread_that_ended_is_replaced() {
        let simulation = Simulation::new();
        let game = &simulation.game;
        let mut link = link(&simulation);
        link.set_enabled(true);
        let dna = changed_dna(&link, game);
        // Nobody hears that this worked.
        link.apply(game.clone(), dna, |_| panic!("a bug that this test wants"));
        assert_eq!(leave_thread(&mut link), WRITE_INTERRUPTED);
        assert_eq!(simulation.state().writes.len(), 1);

        link.import(game.clone(), |_| panic!("a bug that this test wants"));
        // One of them is waiting already, and the other one comes when nobody listens any more.
        for _ in 0..2 {
            let lost = ask(|reply| link.import(game.clone(), reply));
            assert!(lost.recv_timeout(PATIENCE).is_err());
        }
        assert_eq!(leave_thread(&mut link), READ_INTERRUPTED);
        assert!(wait(&ask(|reply| link.import(game.clone(), reply))).is_ok());
        assert_eq!(link.leave_stuck_thread(), None);
    }

    /// A link that left a thread behind while that changes DNA. The receiver gets the answer that
    /// is no longer waited for, and the sender lets the change go on.
    fn link_with_lost_change(
        simulation: &Simulation,
    ) -> (
        LiveLink,
        String,
        Receiver<Result<Applied, String>>,
        Sender<()>,
    ) {
        let game = &simulation.game;
        let (has_begun, go_on) = simulation.hold_write();
        let mut link = link(simulation);
        link.set_enabled(true);
        let dna = changed_dna(&link, game);
        let left_behind = ask(|reply| link.apply(game.clone(), dna.clone(), reply));
        has_begun.recv_timeout(PATIENCE).unwrap();
        link.silence = MOMENT;
        assert_eq!(leave_thread(&mut link), WRITE_UNCONFIRMED);
        link.silence = SILENCE;
        (link, dna, left_behind, go_on)
    }

    #[test]
    fn an_import_waits_for_a_change_that_was_left_behind() {
        let simulation = Simulation::new();
        let game = &simulation.game;
        let (link, dna, _left_behind, go_on) = link_with_lost_change(&simulation);
        // The search only needs the name, which no change of DNA touches.
        assert!(wait(&ask(|reply| link.detect(game.clone(), false, reply))).is_ok());
        let imported = ask(|reply| link.import(game.clone(), reply));
        assert!(imported.recv_timeout(MOMENT * 2).is_err());
        go_on.send(()).unwrap();
        assert_eq!(wait(&imported).unwrap().dna, dna);
    }

    #[test]
    fn a_new_change_waits_for_one_that_was_left_behind() {
        let simulation = Simulation::new();
        let game = &simulation.game;
        let (link, first, left_behind, go_on) = link_with_lost_change(&simulation);
        let second = first.replace("\"shape_pos\" 211", "\"shape_pos\" 77");
        let opened = simulation.state().opened.len();
        let applied = ask(|reply| link.apply(game.clone(), second, reply));
        assert!(applied.recv_timeout(MOMENT * 2).is_err());
        assert_eq!(
            simulation.state().opened.len(),
            opened,
            "it waits before it reads"
        );
        go_on.send(()).unwrap();
        assert_eq!(wait(&applied).unwrap().target.name, "Aella");
        assert!(wait(&left_behind).is_ok(), "the app ignores this answer");
        let strength = || simulation.state().dna()[3 * 4 + 1];
        assert_eq!((strength(), simulation.state().writes.len()), (77, 2));
        wait(&ask(|reply| link.undo(game.clone(), reply))).unwrap();
        assert_eq!(strength(), 211, "Undo restores what the first change left");
    }

    #[test]
    fn dropping_does_not_wait_forever() {
        let simulation = Simulation::new();
        let (mut link, stuck, _go_on) = stuck_link(&simulation);
        link.patience = MOMENT;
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
