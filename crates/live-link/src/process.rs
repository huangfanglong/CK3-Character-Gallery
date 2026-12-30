//! Reading the memory of the running game.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::error::{Error, Result, optional};

/// Addresses that a program can use. Any other value in a pointer field leads to no object.
pub(crate) const USER_SPACE: Range<u64> = 0x1_0000..0x8000_0000_0000;
pub(crate) const PAGE: usize = 0x1000;
pub(crate) const MAX_READ: usize = 256 * 1024 * 1024;
const SEARCH_CHUNK: usize = 4 * 1024 * 1024;
const MAX_INSTANCES: usize = 64;

const TURNED_OFF: &str = "Live Game Link was turned off.";
const GAVE_WAY: &str =
    "The search for the open character ended, because something newer goes first.";
pub(crate) const TOO_LATE: &str =
    "CK3 did not respond in time. The live-game operation was interrupted, and no DNA was written.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    Read,
    Write,
}

/// Memory pages of the same kind.
pub(crate) struct Region {
    pub base: u64,
    pub size: u64,
    /// Whether the game keeps its own objects here: readable, writable, shared with nobody, and not
    /// made for the graphics card.
    pub private: bool,
}

/// The opened game. It is closed when this is dropped.
pub(crate) trait Process {
    /// Address of the executable image.
    fn base(&self) -> u64;
    /// Size of the executable image.
    fn size(&self) -> u64;
    /// Fills all of `buffer`, or returns `false`.
    fn read(&self, address: u64, buffer: &mut [u8]) -> bool;
    /// Returns whether all of `bytes` were written.
    fn write(&self, address: u64, bytes: &[u8]) -> bool;
    /// The region that contains `address`, or `None` behind the last one.
    fn region(&self, address: u64) -> Option<Region>;
    /// Tells for each of the `count` pages from `address` on whether it is in RAM.
    fn in_ram(&self, address: u64, count: usize) -> Vec<bool>;
}

/// Says when a request has to end early. Every step before a change of DNA asks this. A change that
/// has begun is always finished, so a request that was stopped has changed nothing.
#[derive(Default)]
pub(crate) struct Stop {
    /// Raised when the link is turned off.
    pub turned_off: Arc<AtomicBool>,
    /// Raised when something newer goes first.
    pub gives_way: Arc<AtomicBool>,
    pub deadline: Option<Instant>,
    /// Hears every question, which shows that the request is not stuck.
    pub pulse: Arc<Pulse>,
}

impl Stop {
    pub fn check(&self) -> Result<()> {
        let now = self.pulse.beat();
        let problem = if self.turned_off.load(Ordering::Relaxed) {
            TURNED_OFF
        } else if self.gives_way.load(Ordering::Relaxed) {
            GAVE_WAY
        } else if self.deadline.is_some_and(|deadline| now >= deadline) {
            TOO_LATE
        } else {
            return Ok(());
        };
        Err(Error::Stopped(problem))
    }
}

/// Tells whether a thread gets on with its requests. They count from the moment they are made until
/// they are answered, so this also notices a thread that never begins, or ends in between.
pub(crate) struct Pulse(Mutex<Beat>);

#[derive(Clone, Copy)]
struct Beat {
    /// When something happened last.
    at: Instant,
    /// How many requests were not answered yet.
    open: usize,
    /// What the user has to know if nothing happens any more.
    problem: &'static str,
}

impl Default for Pulse {
    fn default() -> Self {
        Self(Mutex::new(Beat {
            at: Instant::now(),
            open: 0,
            problem: TOO_LATE,
        }))
    }
}

impl Pulse {
    pub fn beat(&self) -> Instant {
        let now = Instant::now();
        lock(&self.0).at = now;
        now
    }

    pub fn request_made(&self) {
        let mut beat = lock(&self.0);
        if beat.open == 0 {
            beat.at = Instant::now();
        }
        beat.open += 1;
    }

    /// The work for a request is done, which may have changed DNA, and only its answer is missing.
    /// `problem` is for the case that it never arrives.
    pub fn request_done(&self, problem: &'static str) {
        let mut beat = lock(&self.0);
        (beat.at, beat.problem) = (Instant::now(), problem);
    }

    pub fn request_answered(&self) {
        let mut beat = lock(&self.0);
        *beat = Beat {
            at: Instant::now(),
            open: beat.open - 1,
            problem: TOO_LATE,
        };
    }

    /// For how long nothing has happened, and the problem behind it. `None` without open requests.
    pub fn silence(&self) -> Option<(Duration, &'static str)> {
        let beat = *lock(&self.0);
        (beat.open > 0).then(|| (beat.at.elapsed(), beat.problem))
    }
}

/// Reads from the opened game until the request is stopped.
#[derive(Clone, Copy)]
pub(crate) struct Memory<'a> {
    pub process: &'a dyn Process,
    pub stop: &'a Stop,
}

impl<'a> Memory<'a> {
    pub fn new(process: &'a dyn Process, stop: &'a Stop) -> Self {
        Self { process, stop }
    }

    pub fn read(&self, address: u64, buffer: &mut [u8]) -> Result<()> {
        self.stop.check()?;
        if self.process.read(address, buffer) {
            return Ok(());
        }
        let size = buffer.len();
        Err(format!("CK3 memory changed or became unreadable ({size} bytes requested).").into())
    }

    /// For sizes that come from the game or its executable, which is why they are limited.
    pub fn bytes(&self, address: u64, size: usize) -> Result<Vec<u8>> {
        if size > MAX_READ {
            return Err("The CK3 memory read is invalid.".into());
        }
        let mut bytes = vec![0; size];
        self.read(address, &mut bytes)?;
        Ok(bytes)
    }

    /// Reads fields that belong together at once, so that they fit each other.
    pub fn words<const N: usize>(&self, address: u64) -> Result<[u64; N]> {
        let mut words = [[0; 8]; N];
        self.read(address, words.as_flattened_mut())?;
        Ok(words.map(u64::from_le_bytes))
    }

    pub fn u32(&self, address: u64) -> Result<u32> {
        let mut bytes = [0; 4];
        self.read(address, &mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    /// The pointer that is stored at `address`, if it is readable and can lead to an object.
    pub fn pointer(&self, address: u64) -> Result<Option<u64>> {
        let word = optional(self.words(address))?;
        Ok(word
            .map(|[pointer]| pointer)
            .filter(|pointer| USER_SPACE.contains(pointer)))
    }
}

/// Nothing that is locked in this crate can be left half changed by a panic.
pub(crate) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Searches the game's own memory for objects that start with one of `vtables`.
///
/// It leaves out what is not in RAM. A window that the game shows is there, and reading the rest would
/// fetch it, which can be more than the computer has room for.
pub(crate) fn find_instances(memory: &Memory, vtables: [u64; 2]) -> Result<[Vec<u64>; 2]> {
    let mut found = [Vec::new(), Vec::new()];
    let mut buffer = vec![0; SEARCH_CHUNK];
    let mut address = USER_SPACE.start;
    while address < USER_SPACE.end
        && let Some(region) = memory.process.region(address)
    {
        memory.stop.check()?;
        let end = region.base.saturating_add(region.size);
        if end <= address {
            return Err("CK3’s memory-region enumeration did not advance.".into());
        }
        while region.private && address < end {
            let size = SEARCH_CHUNK.min((end - address) as usize);
            let in_ram = memory.process.in_ram(address, size / PAGE);
            let mut start = address;
            for pages in in_ram.chunk_by(|a, b| a == b) {
                let chunk = &mut buffer[..pages.len() * PAGE];
                // Memory that is released meanwhile cannot supply a trusted object.
                if pages[0] && optional(memory.read(start, chunk))?.is_some() {
                    for (index, word) in chunk.as_chunks().0.iter().enumerate() {
                        let word = u64::from_le_bytes(*word);
                        if let Some(class) = vtables.iter().position(|vtable| *vtable == word) {
                            found[class].push(start + index as u64 * 8);
                        }
                    }
                    if found.iter().any(|objects| objects.len() > MAX_INSTANCES) {
                        return Err(Error::Ambiguous(
                            "CK3 has too many possible interface objects; Live Game Link will not guess.",
                        ));
                    }
                }
                start += chunk.len() as u64;
            }
            address += size as u64;
        }
        address = end;
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const VTABLES: [u64; 2] = [0x1_4000_1000, 0x1_4000_2000];

    /// Regions without gaps: their address, their bytes, and whether they are private and readable.
    struct Heap {
        regions: Vec<(u64, Vec<u8>, bool, bool)>,
        /// The pages that are not in RAM.
        absent: Vec<u64>,
        reads: RefCell<Vec<(u64, usize)>>,
    }

    impl Heap {
        fn new(regions: Vec<(u64, Vec<u8>, bool, bool)>) -> Self {
            Self {
                regions,
                absent: Vec::new(),
                reads: RefCell::default(),
            }
        }

        fn search(&self) -> Result<[Vec<u64>; 2]> {
            find_instances(&Memory::new(self, &Stop::default()), VTABLES)
        }
    }

    impl Process for Heap {
        fn base(&self) -> u64 {
            0
        }

        fn size(&self) -> u64 {
            0
        }

        fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
            self.reads.borrow_mut().push((address, buffer.len()));
            let region = self.regions.iter().rfind(|region| region.0 <= address);
            let region = region.unwrap();
            let bytes = &region.1[(address - region.0) as usize..];
            buffer.copy_from_slice(&bytes[..buffer.len()]);
            region.3
        }

        fn write(&self, _: u64, _: &[u8]) -> bool {
            unreachable!("a search never writes")
        }

        fn region(&self, address: u64) -> Option<Region> {
            let (base, bytes, private, _) =
                self.regions.iter().find(|region| region.0 == address)?;
            Some(Region {
                base: *base,
                size: bytes.len() as u64,
                private: *private,
            })
        }

        fn in_ram(&self, address: u64, count: usize) -> Vec<bool> {
            let pages = (address..).step_by(PAGE).take(count);
            pages.map(|page| !self.absent.contains(&page)).collect()
        }
    }

    fn region(size: usize, objects: &[(usize, u64)]) -> Vec<u8> {
        let mut bytes = vec![0; size];
        for (at, vtable) in objects {
            bytes[*at..at + 8].copy_from_slice(&vtable.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn finds_aligned_objects_in_private_memory() {
        let [window, database] = VTABLES;
        let large = SEARCH_CHUNK + PAGE;
        let objects = [
            (0, window),
            (0x104, window), // not aligned
            (SEARCH_CHUNK - 8, database),
            (SEARCH_CHUNK, window),
            (large - 8, window),
        ];
        let heap = Heap::new(vec![
            (0x1_0000, region(PAGE, &[(0x10, window)]), false, true),
            (0x1_1000, region(PAGE, &[(0x20, window)]), true, false),
            (0x1_2000, region(large, &objects), true, true),
        ]);
        let start = 0x1_2000;
        let expected = [
            vec![start, start + SEARCH_CHUNK as u64, start + large as u64 - 8],
            vec![start + SEARCH_CHUNK as u64 - 8],
        ];
        assert_eq!(heap.search(), Ok(expected));
    }

    #[test]
    fn reads_nothing_that_is_not_in_ram() {
        let [window, _] = VTABLES;
        let start = 0x1_0000;
        let page = |index: usize| start + (index * PAGE) as u64;
        let objects: Vec<_> = (0..6).map(|index| (index * PAGE + 8, window)).collect();
        let mut heap = Heap::new(vec![(start, region(6 * PAGE, &objects), true, true)]);
        heap.absent = vec![page(0), page(3), page(5)];
        let expected = [1, 2, 4].map(|index| page(index) + 8).to_vec();
        assert_eq!(heap.search(), Ok([expected, Vec::new()]));
        assert_eq!(
            *heap.reads.borrow(),
            [(page(1), 2 * PAGE), (page(4), PAGE)],
            "neighbors at once"
        );
    }

    #[test]
    fn refuses_more_objects_than_a_game_can_have() {
        let objects: Vec<_> = (0..=MAX_INSTANCES)
            .map(|index| (index * 8, VTABLES[0]))
            .collect();
        let allowed = Heap::new(vec![(0x1_0000, region(PAGE, &objects[1..]), true, true)]);
        assert_eq!(
            allowed.search().map(|[windows, _]| windows.len()),
            Ok(MAX_INSTANCES)
        );
        let too_many = Heap::new(vec![(0x1_0000, region(PAGE, &objects), true, true)]);
        assert!(matches!(too_many.search(), Err(Error::Ambiguous(_))));
    }

    #[test]
    fn stops_when_the_regions_do_not_go_on() {
        let empty = Heap::new(vec![(0x1_0000, Vec::new(), true, true)]);
        assert!(
            empty
                .search()
                .is_err_and(|error| error.to_string().contains("did not advance"))
        );
    }

    #[test]
    fn limits_a_read_before_it_happens() {
        let (heap, stop) = (Heap::new(Vec::new()), Stop::default());
        let memory = Memory::new(&heap, &stop);
        assert!(memory.bytes(0x1_0000, MAX_READ + 1).is_err());
    }
}
