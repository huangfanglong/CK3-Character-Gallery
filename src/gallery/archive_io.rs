//! Everything that reads or writes files does so on another thread and reports back here.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use archive::{Collection, MAX_NAME_LENGTH, Saved, Settings, SortMode, text_length};
use rune::{FileDialogOptions, FileDialogResult, TextEdit, Tx};

use super::{ArchiveState, Dialog, Gallery};
use crate::sample;
use crate::windows::documents_folder;

/// How often a settings file is read again that another program holds.
const SETTINGS_RETRY: Duration = Duration::from_secs(1);

type Done = Box<dyn FnOnce(Result<Saved, String>) + Send>;

struct Job {
    data_dir: PathBuf,
    collections: Vec<Collection>,
    done: Done,
}

/// Writes the archive, one save after the other.
pub struct Saver {
    jobs: Mutex<Option<Sender<Job>>>,
    waiting: Arc<(Mutex<usize>, Condvar)>,
}

impl Saver {
    pub fn new() -> Saver {
        let (jobs, queue) = channel::<Job>();
        let waiting = Arc::new((Mutex::new(0), Condvar::new()));
        let left = waiting.clone();
        std::thread::spawn(move || {
            for job in queue {
                (job.done)(archive::save(&job.data_dir, &job.collections));
                *left.0.lock().unwrap() -= 1;
                left.1.notify_all();
            }
        });
        Saver {
            jobs: Mutex::new(Some(jobs)),
            waiting,
        }
    }

    fn save(&self, job: Job) {
        *self.waiting.0.lock().unwrap() += 1;
        let sent = match &*self.jobs.lock().unwrap() {
            Some(jobs) => jobs.send(job).map_err(|unsent| unsent.0),
            None => Err(job),
        };
        if let Err(job) = sent {
            *self.waiting.0.lock().unwrap() -= 1;
            (job.done)(Err(
                "The archive is shutting down. No new saves can be queued.".into(),
            ));
        }
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        *self.waiting.0.lock().unwrap() == 0
    }

    /// Takes no more saves and waits for the ones already asked for.
    pub fn finish(&self, limit: Duration) {
        self.jobs.lock().unwrap().take();
        self.wait(limit);
    }

    pub fn wait(&self, limit: Duration) {
        let waiting = self.waiting.0.lock().unwrap();
        let _ = self
            .waiting
            .1
            .wait_timeout_while(waiting, limit, |left| *left > 0);
    }
}

type AfterSave = Box<dyn FnOnce(&mut Gallery, bool, &mut Tx)>;
type AfterDeletion = Box<dyn FnOnce(&mut Gallery, usize, &mut Tx) + Send>;

/// The changes that are being saved. Every save writes the whole archive, so a change is only
/// lost if its own save and all later ones fail.
#[derive(Default)]
pub struct Saves {
    asked: u64,
    /// What follows once it is certain whether a change is saved, oldest first.
    undecided: VecDeque<(u64, AfterSave)>,
    /// Pictures to delete after that: a change that is taken back can need them again.
    unused: Vec<(Vec<String>, AfterDeletion)>,
}

impl Gallery {
    /// Runs `work` on another thread and hands its result to `then`.
    pub fn in_background<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut Gallery, T, &mut Tx) + Send + 'static,
    ) {
        let app = self.app.clone();
        let run = move || {
            let result = work();
            app.update(move |s, tx| then(s, result, tx));
        };
        if let Err(error) = rune::task::spawn("gallery", run) {
            eprintln!("A background task could not start: {error}");
        }
    }

    /// Behind "Try again". One attempt after the other: opening can also write the archive.
    pub fn try_again(&mut self) {
        if matches!(self.archive, ArchiveState::Failed(_)) {
            self.archive = ArchiveState::Opening;
            self.open_archive();
        }
    }

    pub(crate) fn open_archive(&mut self) {
        let data_dir = self.data_dir.clone();
        let read = move || {
            let opened = archive::open(&data_dir)?;
            let settings = Settings::load(&data_dir, data_dir.parent());
            Ok::<_, String>((opened, settings))
        };
        self.in_background(read, |s, result, tx| match result {
            Ok((opened, settings)) => s.show_archive(opened, settings, tx),
            Err(error) => {
                s.archive = ArchiveState::Failed(error);
                s.warning = None;
                s.collections = vec![Collection::new("Default")];
                s.own = Some(vec![Collection::new("Default")]);
                s.open = "Default".into();
                s.inform("Your archive could not be opened.", tx);
            }
        });
    }

    fn show_archive(
        &mut self,
        opened: archive::Opened,
        settings: Result<Settings, String>,
        tx: &mut Tx,
    ) {
        self.archive = ArchiveState::Open;
        self.settings_loaded = settings.is_ok();
        self.settings = settings.unwrap_or_default();
        self.collections = opened.collections;
        self.own = None;
        if self.collections.iter().all(|c| c.characters.is_empty()) {
            self.own = Some(std::mem::replace(
                &mut self.collections,
                vec![sample::collection()],
            ));
        }
        self.open = self.collections[0].name.clone();
        self.sort = self.collections[0].sort_mode.unwrap_or(SortMode::Recent);
        self.warning = opened.warning;
        if let Some(warning) = self.warning.clone() {
            self.inform(warning, tx);
        }
        self.sync_dock();
        /* If this does not work yet, `poll_settings` tries it again. */
        let _ = self.load_dock_settings();
        if self.waits_for_settings() {
            tx.wake_after(SETTINGS_RETRY);
        }
        tx.instant();
    }

    fn waits_for_settings(&self) -> bool {
        self.archive == ArchiveState::Open && !(self.settings_loaded && self.dock.has_settings())
    }

    /// Another program can hold a settings file at the start. The user's choices are still in
    /// there, so it is read again until that works. True if something changed.
    pub fn poll_settings(&mut self, now: f64, tx: &mut Tx) -> bool {
        if !self.waits_for_settings() || now < self.next_settings_look {
            return false;
        }
        self.next_settings_look = now + SETTINGS_RETRY.as_secs_f64();
        tx.wake_after(SETTINGS_RETRY);
        let gallery = !self.settings_loaded && self.load_settings().is_ok();
        let dock = !self.dock.has_settings() && self.load_dock_settings().is_ok();
        gallery | dock
    }

    fn load_settings(&mut self) -> Result<(), String> {
        self.settings = Settings::load(&self.data_dir, self.data_dir.parent())?;
        self.settings_loaded = true;
        self.sync_dock();
        Ok(())
    }

    /// Without its archive the gallery is empty or a sample, while the file on disk is not.
    pub(super) fn archive_is_open(&mut self, action: &str, tx: &mut Tx) -> bool {
        if self.archive == ArchiveState::Open {
            return true;
        }
        self.inform(
            format!(
                "Nothing was {action}, because your archive is not open. Choose Try again in the gallery first."
            ),
            tx,
        );
        false
    }

    /// Saves everything as it is now. `then` learns whether the change is saved. If it is not,
    /// `then` takes back that change and nothing else.
    pub fn save(&mut self, tx: &mut Tx, then: impl FnOnce(&mut Gallery, bool, &mut Tx) + 'static) {
        if !self.archive_is_open("saved", tx) {
            return then(self, false, tx);
        }
        if self.is_sample() {
            return then(self, true, tx);
        }
        self.sync_dock();
        self.saves.asked += 1;
        let number = self.saves.asked;
        self.saves.undecided.push_back((number, Box::new(then)));
        let app = self.app.clone();
        self.saver.save(Job {
            data_dir: self.data_dir.clone(),
            collections: self.collections.clone(),
            done: Box::new(move |result| app.update(move |s, tx| s.saved(number, result, tx))),
        });
    }

    pub fn is_saving(&self) -> bool {
        !self.saves.undecided.is_empty()
    }

    fn saved(&mut self, number: u64, result: Result<Saved, String>, tx: &mut Tx) {
        match result {
            Ok(saved) => {
                if saved.copies_removed > 0 {
                    self.warning
                        .take_if(|warning| warning.contains("recovery copy"));
                }
                while let Some((_, then)) = self
                    .saves
                    .undecided
                    .pop_front_if(|(change, _)| *change <= number)
                {
                    then(self, true, tx);
                }
                if let Some(problem) = saved.problem {
                    self.inform(problem, tx);
                }
            }
            /* The next save contains this change as well. */
            Err(_) if number < self.saves.asked => {}
            Err(detail) => {
                self.inform(
                    format!(
                        "The archive could not be saved. Your latest changes may not persist. {detail}"
                    ),
                    tx,
                );
                while let Some((_, then)) = self
                    .saves
                    .undecided
                    .pop_back_if(|(change, _)| *change <= number)
                {
                    then(self, false, tx);
                }
                if !self.has_collection(&self.open) {
                    let first = self.collections[0].name.clone();
                    self.show_collection(&first, tx);
                }
                self.sync_dock();
            }
        }
        if !self.is_saving() {
            for (images, then) in std::mem::take(&mut self.saves.unused) {
                self.delete_unused(images, then);
            }
        }
    }

    pub fn save_now(&mut self, tx: &mut Tx) {
        self.save(tx, |s, saved, tx| {
            if saved {
                s.done("Archive saved.", tx);
            }
        });
    }

    /// Changes the gallery's settings, but never before the user's choices were read.
    pub fn change_settings(&mut self, tx: &mut Tx, change: impl FnOnce(&mut Settings)) {
        if self.archive != ArchiveState::Open {
            return;
        }
        if !self.settings_loaded
            && let Err(error) = self.load_settings()
        {
            return self.inform(error, tx);
        }
        change(&mut self.settings);
        if let Err(error) = self.settings.save(&self.data_dir) {
            self.inform(error, tx);
        }
    }

    /// Deletes portrait files that no character uses any more. `then` hears how many of them
    /// could not be deleted.
    pub fn delete_unused(
        &mut self,
        images: Vec<String>,
        then: impl FnOnce(&mut Gallery, usize, &mut Tx) + Send + 'static,
    ) {
        if self.is_saving() {
            return self.saves.unused.push((images, Box::new(then)));
        }
        let used = |image: &String| {
            self.collections
                .iter()
                .flat_map(|collection| &collection.characters)
                .any(|character| character.images.contains(image))
        };
        /* The characters of the sample have portraits without files. */
        let is_unused = |image: &String| !image.is_empty() && !used(image);
        let mut unused: Vec<String> = images.into_iter().filter(is_unused).collect();
        unused.sort();
        unused.dedup();
        let data_dir = self.data_dir.clone();
        self.in_background(
            move || {
                let deleted = unused
                    .iter()
                    .map(|image| archive::delete_image(&data_dir, image));
                deleted.filter(Result::is_err).count()
            },
            then,
        );
    }

    /// The name itself, or with a number behind it when a collection has that name already.
    pub fn free_collection_name(&self, name: &str) -> String {
        archive::unique_collection_name(&self.collections, name)
    }

    pub fn choose_import(&mut self, tx: &mut Tx) {
        if !self.archive_is_open("imported", tx) {
            return;
        }
        let options = FileDialogOptions::default();
        tx.open_folder(options, |s: &mut Gallery, answer, _| {
            let Some(folder) = chosen(answer) else { return };
            s.in_background(
                move || archive::read_export(&folder),
                |s, result, tx| match result {
                    /* The user may have opened something else meanwhile. */
                    Ok(_) if s.dialog.is_some() => {}
                    Ok(info) => {
                        let name = s.free_collection_name(&info.name);
                        s.dialog = Some(Dialog::Import {
                            folder: info.folder,
                            name: TextEdit::new(name),
                            busy: false,
                        });
                    }
                    Err(error) => s.inform(error, tx),
                },
            );
        });
    }

    pub fn import(&mut self, tx: &mut Tx) {
        let Some(Dialog::Import { folder, name, busy }) = &mut self.dialog else {
            return;
        };
        /* Copying the portraits takes a moment. A second click must not import it again. */
        if *busy {
            return;
        }
        let (folder, wanted) = (folder.clone(), name.text.trim().to_owned());
        if let Err(problem) = self.check_new_name(&wanted, None) {
            let problem = problem.replace(
                "already exists.",
                "already exists. Choose a different name to import it as a separate collection.",
            );
            return self.reject_name(problem, tx);
        }
        if let Some(Dialog::Import { busy, .. }) = &mut self.dialog {
            *busy = true;
        }
        let data_dir = self.data_dir.clone();
        self.in_background(
            move || archive::import_collection(&data_dir, &folder, &wanted),
            |s, result, tx| match result {
                Ok(imported) => s.add_imported(imported, tx),
                Err(error) => {
                    if let Some(Dialog::Import { busy, .. }) = &mut s.dialog {
                        *busy = false;
                    }
                    s.inform(error, tx);
                }
            },
        );
    }

    fn add_imported(&mut self, mut imported: Collection, tx: &mut Tx) {
        let sample = self.leave_sample();
        /* Another collection can have taken the name in the meantime. */
        imported.name = self.free_collection_name(&imported.name);
        let name = imported.name.clone();
        let images: Vec<String> = imported
            .characters
            .iter()
            .flat_map(|c| c.images.clone())
            .collect();
        self.collections.push(imported);
        self.dialog
            .take_if(|dialog| matches!(dialog, Dialog::Import { .. }));
        if self.dialog.is_none() {
            self.show_collection(&name, tx);
        }
        self.save(tx, move |s, saved, tx| {
            if saved {
                s.done("Collection imported into the archive.", tx);
            } else if let Some(sample) = sample {
                s.collections.retain(|c| c.name != name);
                s.return_to_sample(sample, tx);
                s.delete_unused(images, |_, _, _| {});
            }
        });
    }

    pub fn choose_export(&mut self, tx: &mut Tx) {
        if self.is_sample() {
            return self.inform("Start a local collection before exporting it.", tx);
        }
        let Some(collection) = self.collection() else {
            return;
        };
        let parent = self
            .last_export_folder
            .clone()
            .or_else(documents_folder)
            .unwrap_or_default();
        let suggested = archive::export_folder(&parent, &collection.name);
        let options = FileDialogOptions {
            title: "Export collection".into(),
            directory: Some(parent),
            file_name: suggested
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
            ..Default::default()
        };
        tx.save_file(options, |s: &mut Gallery, answer, tx| {
            let Some(folder) = chosen(answer) else { return };
            if !folder.exists() {
                s.export(folder, false);
            } else if archive::is_export(&folder) {
                s.dialog = Some(Dialog::ReplaceExport { folder });
            } else {
                s.inform(
                    "A same-named folder already exists and is not a collection export. Choose another location.",
                    tx,
                );
            }
        });
    }

    pub fn export(&mut self, folder: PathBuf, replace: bool) {
        self.dialog = None;
        let Some(collection) = self.collection().cloned() else {
            return;
        };
        let data_dir = self.data_dir.clone();
        self.in_background(
            move || {
                archive::export_collection(&data_dir, &collection, &folder, replace)
                    .map(|()| folder)
            },
            |s, result, tx| match result {
                Ok(folder) => {
                    s.last_export_folder = folder.parent().map(PathBuf::from);
                    s.done(format!("Collection exported to {}", folder.display()), tx);
                }
                Err(error) => s.inform(error, tx),
            },
        );
    }

    pub fn open_archive_folder(&mut self, tx: &mut Tx) {
        if !self.data_dir.is_dir() {
            return self.inform("The archive location is not a folder.", tx);
        }
        let folder = self.data_dir.clone();
        if let Err(error) = tx.open_path(&folder) {
            self.inform(
                format!("The archive folder could not be opened: {error}"),
                tx,
            );
        }
    }

    /// Why a collection cannot have this name, in the words the user sees.
    pub fn check_new_name(&self, name: &str, except: Option<&str>) -> Result<(), String> {
        if name.is_empty() {
            return Err(String::new());
        }
        if text_length(name) > MAX_NAME_LENGTH {
            return Err(format!(
                "Collection names cannot exceed {MAX_NAME_LENGTH} characters."
            ));
        }
        let own = self.own.as_ref().unwrap_or(&self.collections);
        let taken = own.iter().any(|collection| {
            Some(collection.name.as_str()) != except
                && collection.name.to_lowercase() == name.to_lowercase()
        });
        if taken {
            Err("A collection with that name already exists.".into())
        } else {
            Ok(())
        }
    }

    /// Says what is wrong with a name and leaves the field ready for another one.
    pub fn reject_name(&mut self, problem: String, tx: &mut Tx) {
        if !problem.is_empty() {
            self.inform(problem, tx);
        }
        tx.focus("dialog-name", true);
    }
}

fn chosen(answer: FileDialogResult) -> Option<PathBuf> {
    answer.ok().flatten()
}
