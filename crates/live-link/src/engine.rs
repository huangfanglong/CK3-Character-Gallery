//! Carries out the requests of the app, one after the other.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::image::Image;
use crate::layout::{Layout, window_vtable};
use crate::process::{Access, Memory, Process, Stop};
use crate::session::{Fingerprint, Session};
use crate::{Applied, Game, Import, Target, catalog, dna, windows};

const SETUP_PAUSE: i64 = 5_000;
const MAX_SETUP_PAUSE: i64 = 60_000;
const UNDO_LIFETIME: i64 = 18_000;

pub(crate) type OpenGame = Box<dyn Fn(&Game, Access) -> Result<Box<dyn Process>> + Send>;

/// Tells the time in milliseconds since 1970.
pub(crate) type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub(crate) struct Engine {
    open: OpenGame,
    clock: Clock,
    /// Where CK3 can keep the configuration of its mods.
    user_data: Vec<PathBuf>,
    cache_file: PathBuf,
    session: Option<Session>,
    setup_failure: Option<SetupFailure>,
    undo: Option<Undo>,
    /// Locked while the game is changed. An engine that takes the place of another one that is
    /// stuck gets the same lock.
    pub changes: Arc<Mutex<()>>,
}

struct SetupFailure {
    game: Game,
    error: Error,
    pause: i64,
    retry_at: i64,
}

#[derive(Clone)]
struct Undo {
    fingerprint: Fingerprint,
    original: Vec<u8>,
    applied: Vec<u8>,
    expires_at: i64,
}

impl Engine {
    pub fn new(cache_file: PathBuf) -> Self {
        let clock = || {
            let since_1970 = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            since_1970.as_millis() as i64
        };
        let user_data = catalog::user_data_folders();
        Self::with(
            Box::new(windows::open),
            Arc::new(clock),
            user_data,
            cache_file,
        )
    }

    pub fn with(
        open: OpenGame,
        clock: Clock,
        user_data: Vec<PathBuf>,
        cache_file: PathBuf,
    ) -> Self {
        Self {
            open,
            clock,
            user_data,
            cache_file,
            session: None,
            setup_failure: None,
            undo: None,
            changes: Arc::default(),
        }
    }

    /// Forgets the game and everything about it, also what could be undone.
    pub fn reset(&mut self) {
        self.session = None;
        self.setup_failure = None;
        self.undo = None;
    }

    /// Looks for the open character. The app asks once a second, so searches that failed pause.
    ///
    /// `resumed` marks the first time after CK3 came back to the front. Whatever failed before may
    /// work now, so it starts without the pauses. Only the search of the whole heap keeps its own,
    /// because it takes long.
    pub fn detect(&mut self, game: &Game, resumed: bool, stop: &Stop) -> Result<Target> {
        check_game(game)?;
        if resumed {
            self.setup_failure = None;
            if let Some(session) = &mut self.session {
                session.forget_static_failures();
            }
        }
        let (session, process) = self.open_game(game, Access::Read, true, stop)?;
        let memory = Memory::new(&*process, stop);
        Ok(session.read_character(&memory, true)?.target())
    }

    pub fn import(&mut self, game: &Game, stop: &Stop) -> Result<Import> {
        check_game(game)?;
        self.undo = None;
        // An older change could still write its DNA, or take it back.
        drop(begin_change(&self.changes, stop)?);
        let (session, process) = self.open_game(game, Access::Read, false, stop)?;
        let memory = Memory::new(&*process, stop);
        let character = session.read_character(&memory, false)?;
        Ok(Import {
            dna: dna::to_persistent(&character.raw, &session.catalog)?,
            target: character.target(),
            gene_count: session.catalog.genes.len(),
        })
    }

    pub fn apply(&mut self, game: &Game, dna: &str, stop: &Stop) -> Result<Applied> {
        check_game(game)?;
        self.undo = None;
        // The DNA that is read here has to be the original for Undo, so an older change ends first.
        drop(begin_change(&self.changes, stop)?);
        let (session, process) = self.open_game(game, Access::Read, false, stop)?;
        let memory = Memory::new(&*process, stop);
        let expected = session.read_character(&memory, false)?;
        let raw = dna::to_raw(dna, &session.catalog, &expected.raw)?;
        drop(process);

        // The game went on running, so the character is read again right before the change.
        let (session, process) = self.open_game(game, Access::Write, false, stop)?;
        let memory = Memory::new(&*process, stop);
        let current = session.read_character(&memory, false)?;
        check_same(&current.fingerprint, &expected.fingerprint)?;
        if current.raw != expected.raw {
            let problem = "The character’s DNA changed after the preview. No DNA was written.";
            return Err(problem.into());
        }
        let address = current.dna_address();
        let _change = begin_change(&self.changes, stop)?;
        if !write_verified(&*process, address, &raw) {
            let problem = if write_verified(&*process, address, &current.raw) {
                "The DNA write did not verify, so the original DNA was restored."
            } else {
                "The DNA write did not verify and rollback could not be confirmed. Do not save this CK3 session until you have checked the character."
            };
            return Err(problem.into());
        }
        let expires_at = (self.clock)() + UNDO_LIFETIME;
        let target = current.target();
        self.undo = Some(Undo {
            fingerprint: current.fingerprint,
            original: current.raw,
            applied: raw,
            expires_at,
        });
        Ok(Applied {
            target,
            undo_until: expires_at,
        })
    }

    pub fn undo(&mut self, game: &Game, stop: &Stop) -> Result<Target> {
        check_game(game)?;
        let now = (self.clock)();
        self.undo = self.undo.take().filter(|undo| now < undo.expires_at);
        let undo = self
            .undo
            .clone()
            .ok_or("The guarded undo window has expired.")?;
        let (session, process) = self.open_game(game, Access::Write, false, stop)?;
        let memory = Memory::new(&*process, stop);
        let current = session.read_character(&memory, false)?;
        check_same(&current.fingerprint, &undo.fingerprint)?;
        if current.raw != undo.applied {
            return Err("CK3 changed the DNA after it was applied. Undo was refused to avoid overwriting a newer change.".into());
        }
        let _change = begin_change(&self.changes, stop)?;
        if !write_verified(&*process, current.dna_address(), &undo.original) {
            return Err(
                "Undo could not be verified. Check the character before saving this CK3 session."
                    .into(),
            );
        }
        self.undo = None;
        Ok(current.target())
    }

    /// Opens the game together with what is known about it.
    fn open_game(
        &mut self,
        game: &Game,
        access: Access,
        background: bool,
        stop: &Stop,
    ) -> Result<(&mut Session, Box<dyn Process>)> {
        let session = match self.session.take() {
            Some(session) if is_same_game(&session.game, game) => session,
            _ => self.prepare_session(game, background, stop)?,
        };
        let session = self.session.insert(session);
        let process = (self.open)(game, access)?;
        let has_window_vtable = process.size() >= session.layout.window_vtable.into();
        if process.base() != session.image.base || !has_window_vtable {
            return Err("CK3’s executable image changed. Restart Live Game Link.".into());
        }
        Ok((session, process))
    }

    /// Finds out what has to be known about a running CK3.
    ///
    /// That reads, hashes and analyses all of ck3.exe. After a failure the one-second poll waits
    /// longer each time, up to a minute. The app offers no action before a character is found, so
    /// returning to CK3 is what retries at once (see `detect`), as do a restarted CK3 and turning
    /// the link off and on.
    fn prepare_session(&mut self, game: &Game, background: bool, stop: &Stop) -> Result<Session> {
        let failure = self
            .setup_failure
            .as_ref()
            .filter(|last| is_same_game(&last.game, game));
        if let Some(failure) = failure
            && background
            && (self.clock)() < failure.retry_at
        {
            return Err(failure.error.clone());
        }
        let pause = failure.map_or(SETUP_PAUSE, |last| (last.pause * 2).min(MAX_SETUP_PAUSE));
        let process = (self.open)(game, Access::Read)?;
        let session = self.set_up(game, &Memory::new(&*process, stop));
        if !session.as_ref().is_err_and(Error::is_stopped) {
            self.setup_failure = session.as_ref().err().map(|error| SetupFailure {
                game: game.clone(),
                error: error.clone(),
                pause,
                retry_at: (self.clock)() + pause,
            });
        }
        session
    }

    fn set_up(&self, game: &Game, memory: &Memory) -> Result<Session> {
        let path = Path::new(&game.executable);
        let (executable, exe_hash) = read_executable(path, memory.stop)?;
        let image = Image::load(memory, &executable)?;
        drop(executable);
        let window_vtable = window_vtable(&image)?;
        let layout = match Layout::load(&self.cache_file, &exe_hash, window_vtable) {
            Some(layout) => layout,
            None => {
                let layout = Layout::find(memory, &image)?;
                // Without the file the layout is only found again next time.
                let _ = layout.save(&self.cache_file, &exe_hash);
                layout
            }
        };
        let catalog = catalog::load(path, &self.user_data, memory.stop)?;
        Ok(Session::new(
            game.clone(),
            catalog,
            image,
            layout,
            exe_hash,
            self.clock.clone(),
        ))
    }
}

fn check_game(game: &Game) -> Result<()> {
    let path = game.executable.to_lowercase();
    let on_drive = matches!(path.as_bytes(), [b'a'..=b'z', b':', b'\\' | b'/', ..]);
    if game.pid == 0 || !on_drive || !path.ends_with(r"\ck3.exe") {
        return Err("Focus CK3 before using Live Game Link.".into());
    }
    Ok(())
}

fn is_same_game(a: &Game, b: &Game) -> bool {
    a.pid == b.pid && a.executable.to_lowercase() == b.executable.to_lowercase()
}

fn check_same(current: &Fingerprint, expected: &Fingerprint) -> Result<()> {
    if current != expected {
        let problem =
            "The CK3 character window, character, or DNA location changed. No DNA was written.";
        return Err(problem.into());
    }
    Ok(())
}

/// Waits until nobody else changes the game, and keeps others from it. An engine that was stuck and
/// goes on later is stopped here, because the one in its place may have changed the game since.
fn begin_change<'a>(changes: &'a Mutex<()>, stop: &Stop) -> Result<MutexGuard<'a, ()>> {
    loop {
        let change = changes.try_lock();
        stop.check()?;
        match change {
            Ok(change) => return Ok(change),
            Err(TryLockError::Poisoned(change)) => return Ok(change.into_inner()),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(5)),
        }
    }
}

/// Writes `raw` and reads it back. This never asks whether the request was stopped: a change that
/// has begun is always finished and checked.
fn write_verified(process: &dyn Process, address: u64, raw: &[u8]) -> bool {
    let mut written = vec![0; raw.len()];
    process.write(address, raw) && process.read(address, &mut written) && written == raw
}

/// The content of `ck3.exe` and its SHA-256, which tells one build from another.
fn read_executable(path: &Path, stop: &Stop) -> Result<(Vec<u8>, String)> {
    let unreadable = |error| format!("CK3’s executable could not be read. {error}");
    let mut file = File::open(path).map_err(unreadable)?;
    let size = file.metadata().map_err(unreadable)?.len();
    let mut bytes = Vec::with_capacity(size as usize);
    let mut hash = Sha256::new();
    loop {
        stop.check()?;
        let start = bytes.len();
        let count = (&mut file)
            .take(1024 * 1024)
            .read_to_end(&mut bytes)
            .map_err(unreadable)?;
        if count == 0 {
            return Ok((bytes, format!("{:x}", hash.finalize())));
        }
        hash.update(&bytes[start..]);
    }
}

#[cfg(test)]
mod tests;
