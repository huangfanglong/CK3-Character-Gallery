use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{from_ref, null, null_mut};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, ClipCursor, GetClipCursor, GetCursorPos, GetMessageW, HC_ACTION, HHOOK,
    KillTimer, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, PostQuitMessage, PostThreadMessageW,
    SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL, WM_APP, WM_MOUSEMOVE, WM_QUIT,
    WM_TIMER,
};

use crate::geometry::Rect;
use crate::win::{PhysicalPixels, rect};

/// Milliseconds between two looks at the pointer while it is kept in the game.
const WATCH_INTERVAL: u32 = 16;

/// The message that announces a new dock to the thread.
const NEW_DOCK: u32 = WM_APP;

/// Where the dock is on the screen, in physical pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guard {
    /// The game's own picture, without title bar and borders.
    pub game: Rect,
    /// The parts of the dock that the user can point at, but not the portrait frame.
    pub regions: Vec<Rect>,
    /// Whether the game is in front. While the dock has the keyboard instead, the pointer can
    /// still be set free, but it is not caught again.
    pub engages: bool,
}

/// Keeps the pointer a little below the top edge of the game while it is over the dock. The game
/// would move its map if the pointer touched that edge.
///
/// The pointer is free again as soon as it leaves the dock, the dock is hidden, this guard is
/// dropped, or anything goes wrong.
pub struct CursorGuard {
    docks: Sender<Option<Guard>>,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl CursorGuard {
    /// The height of the strip at the top edge that the pointer cannot enter. The dock must reach
    /// below it, or the pointer would leave the dock at once.
    pub const INSET: i32 = 6;

    /// Does nothing before a dock is set.
    pub fn new() -> CursorGuard {
        CursorGuard::with(Windows::default)
    }

    fn with<P: Pointer>(pointer: impl FnOnce() -> P + Send + 'static) -> CursorGuard {
        let (docks, new_docks) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let thread = thread::spawn(move || run(pointer(), &new_docks, &ready));
        // Without its number, the thread has ended and there is nothing to guard.
        let thread_id = started.recv().unwrap_or(0);
        CursorGuard {
            docks,
            thread_id,
            thread: Some(thread),
        }
    }

    /// Tells where the dock is now, or that it is hidden. Mouse messages are only watched while
    /// it is visible.
    pub fn set(&self, dock: Option<Guard>) {
        let _ = self.docks.send(dock);
        // SAFETY: a message without data. If the thread is gone, nothing happens.
        unsafe { PostThreadMessageW(self.thread_id, NEW_DOCK, 0, 0) };
    }
}

impl Default for CursorGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for CursorGuard {
    /// Returns when the pointer is free.
    fn drop(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        // SAFETY: as in `set`. Repeated in case the thread has too many messages at the moment.
        while !thread.is_finished()
            && unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) } == 0
        {
            thread::sleep(Duration::from_millis(1));
        }
        let _ = thread.join();
    }
}

/// The pointer as Windows knows it. Tests replace it.
trait Pointer: 'static {
    fn position(&self) -> Option<(i32, i32)>;

    /// The area that the pointer cannot leave.
    fn area(&self) -> Option<Rect>;

    /// The display that is closest to a point.
    fn display(&self, x: i32, y: i32) -> Option<Rect>;

    /// Keeps the pointer in an area or sets it free. Returns whether that worked.
    fn set_area(&self, area: Option<Rect>) -> bool;

    /// Turns the calls of `Watch::moved` on or off. Returns whether they are on.
    fn set_hook(&mut self, on: bool) -> bool;

    /// Turns the calls of `Watch::check` on or off.
    fn set_timer(&mut self, on: bool);
}

/// Decides when the pointer is kept in the game.
struct Watch<P: Pointer> {
    pointer: P,
    dock: Option<Guard>,
    /// Where the pointer is kept at the moment.
    area: Option<Rect>,
    /// Without the hook, the timer has to notice the pointer as well.
    has_hook: bool,
}

impl<P: Pointer> Watch<P> {
    fn new(pointer: P) -> Watch<P> {
        Watch {
            pointer,
            dock: None,
            area: None,
            has_hook: false,
        }
    }

    fn set(&mut self, dock: Option<Guard>) {
        let game = |dock: &Option<Guard>| dock.as_ref().map(|dock| dock.game);
        if game(&self.dock) != game(&dock) {
            self.release();
        }
        self.dock = dock;
        self.has_hook = self.pointer.set_hook(self.dock.is_some());
        self.update_timer();
        self.engage();
    }

    fn update_timer(&mut self) {
        let is_visible = self.dock.is_some();
        self.pointer
            .set_timer(self.area.is_some() || is_visible && !self.has_hook);
    }

    /// The pointer is about to move here. This is known before the game notices it.
    fn moved(&mut self, x: i32, y: i32) {
        if !self.can_engage() {
            return;
        }
        // A fast movement aims beyond the screen. Windows stops the pointer at its edge.
        let (x, y) = match self.pointer.display(x, y) {
            Some(display) if display.width > 0 && display.height > 0 => (
                x.clamp(display.x, display.right() - 1),
                y.clamp(display.y, display.bottom() - 1),
            ),
            _ => (x, y),
        };
        if self.is_dock(x, y) {
            self.engage()
        } else {
            self.release()
        }
    }

    fn can_engage(&self) -> bool {
        self.dock.as_ref().is_some_and(|dock| dock.engages)
    }

    fn is_dock(&self, x: i32, y: i32) -> bool {
        self.dock
            .iter()
            .flat_map(|dock| &dock.regions)
            .any(|region| region.contains(x, y))
    }

    fn is_over_dock(&self) -> bool {
        self.pointer
            .position()
            .is_some_and(|(x, y)| self.is_dock(x, y))
    }

    /// Keeps the pointer in the game if it is over the dock.
    fn engage(&mut self) {
        if self.area.is_some() {
            return self.check();
        }
        if !self.can_engage() {
            return;
        }
        let Some(dock) = &self.dock else { return };
        let Some(area) = below_top_edge(dock.game) else {
            return;
        };
        // This row is where a pointer from the top edge lands. It must not leave the dock there.
        let reaches_below = |region: &Rect| (region.y..region.bottom()).contains(&area.y);
        // The pointer may have left the dock since the message that led here.
        if dock.regions.iter().any(reaches_below)
            && self.is_over_dock()
            && self.pointer.set_area(Some(area))
        {
            self.area = Some(area);
            self.update_timer();
        }
    }

    /// Movements outside of the dock can be missed, and the game or another overlay may replace
    /// the area while the pointer is still over the dock.
    fn check(&mut self) {
        let Some(area) = self.area else {
            if !self.has_hook {
                self.engage();
            }
            return;
        };
        let is_kept = self.is_over_dock()
            && self
                .pointer
                .area()
                .is_some_and(|current| current == area || self.pointer.set_area(Some(area)));
        if !is_kept {
            self.release();
        }
    }

    fn release(&mut self) {
        if self.area.take().is_some() {
            self.pointer.set_area(None);
            self.update_timer();
        }
    }
}

impl<P: Pointer> Drop for Watch<P> {
    fn drop(&mut self) {
        self.set(None);
    }
}

fn below_top_edge(game: Rect) -> Option<Rect> {
    let height = game.height - CursorGuard::INSET;
    (game.width > 0 && height > 0).then_some(Rect {
        y: game.y + CursorGuard::INSET,
        height,
        ..game
    })
}

type OnMove = Box<dyn Fn(i32, i32)>;

thread_local! {
    /// Passes movements on to the watch of this thread, because the hook gets nothing of ours.
    static ON_MOVE: RefCell<Option<OnMove>> = const { RefCell::new(None) };
}

fn run<P: Pointer>(pointer: P, new_docks: &Receiver<Option<Guard>>, ready: &Sender<u32>) {
    let _pixels = PhysicalPixels::enter();
    // Only this function keeps the watch, so that its end sets the pointer free, even in a panic.
    let watch = Rc::new(RefCell::new(Watch::new(pointer)));
    let hooked = Rc::downgrade(&watch);
    ON_MOVE.set(Some(Box::new(move |x, y| {
        // If the watch is busy, the timer or the next movement makes up for this one.
        if let Some(watch) = hooked.upgrade()
            && let Ok(mut watch) = watch.try_borrow_mut()
        {
            watch.moved(x, y);
        }
    })));

    let mut message = MSG::default();
    // SAFETY: `message` is a valid place. Looking for a message creates the queue, without which
    // the thread could not get any.
    unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE) };
    // SAFETY: always works.
    let _ = ready.send(unsafe { GetCurrentThreadId() });
    // SAFETY: as above. The hook is called while this waits.
    while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
        match message.message {
            NEW_DOCK => new_docks
                .try_iter()
                .for_each(|dock| watch.borrow_mut().set(dock)),
            WM_TIMER => watch.borrow_mut().check(),
            _ => {}
        }
    }
}

#[derive(Default)]
struct Windows {
    hook: HHOOK,
    timer: usize,
}

impl Pointer for Windows {
    fn position(&self) -> Option<(i32, i32)> {
        let mut point = POINT::default();
        // SAFETY: `point` is a valid place.
        let found = unsafe { GetCursorPos(&mut point) } != 0;
        found.then_some((point.x, point.y))
    }

    fn area(&self) -> Option<Rect> {
        let mut area = RECT::default();
        // SAFETY: `area` is a valid place.
        let found = unsafe { GetClipCursor(&mut area) } != 0;
        found.then(|| rect(area))
    }

    fn display(&self, x: i32, y: i32) -> Option<Rect> {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` is a valid place and knows its size.
        let found = unsafe {
            let display = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(display, &mut info) != 0
        };
        found.then(|| rect(info.rcMonitor))
    }

    fn set_area(&self, area: Option<Rect>) -> bool {
        let area = area.map(|area| RECT {
            left: area.x,
            top: area.y,
            right: area.right(),
            bottom: area.bottom(),
        });
        // SAFETY: the area is valid during the call; without one, the pointer is set free.
        unsafe { ClipCursor(area.as_ref().map_or(null(), from_ref)) != 0 }
    }

    fn set_hook(&mut self, on: bool) -> bool {
        // SAFETY: the function has the right type and stays valid. Hooks of this kind are called
        // on the thread that installs them, which also removes this one.
        unsafe {
            if on && self.hook.is_null() {
                // Without a module on purpose: with the wrong one, Windows installs a hook that
                // it never calls.
                self.hook = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), null_mut(), 0);
                // Every mouse message waits for this thread, also while the game keeps all
                // processors busy.
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            } else if !on && !self.hook.is_null() {
                UnhookWindowsHookEx(self.hook);
                self.hook = null_mut();
            }
        }
        !self.hook.is_null()
    }

    fn set_timer(&mut self, on: bool) {
        // SAFETY: a timer without a window belongs to this thread.
        unsafe {
            if on && self.timer == 0 {
                self.timer = SetTimer(null_mut(), 0, WATCH_INTERVAL, None);
            } else if !on && self.timer != 0 {
                KillTimer(null_mut(), self.timer);
                self.timer = 0;
            }
        }
    }
}

/// Windows calls this before a mouse message reaches the game.
unsafe extern "system" fn on_mouse(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && message == WM_MOUSEMOVE as WPARAM {
        // SAFETY: this is the data of mouse messages.
        let POINT { x, y } = unsafe { (*(data as *const MSLLHOOKSTRUCT)).pt };
        let moved = AssertUnwindSafe(|| {
            ON_MOVE.with_borrow(|on_move| on_move.iter().for_each(|moved| moved(x, y)));
        });
        if catch_unwind(moved).is_err() {
            // SAFETY: ends the thread, which sets the pointer free.
            unsafe { PostQuitMessage(1) };
        }
    }
    // SAFETY: passes the message on unchanged.
    unsafe { CallNextHookEx(null_mut(), code, message, data) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::time::Instant;
    use windows_sys::Win32::UI::WindowsAndMessaging::PM_REMOVE;

    const GAME: Rect = Rect {
        x: 100,
        y: 50,
        width: 1000,
        height: 800,
    };
    /// The dock at the top of the game, and its menu below.
    const DOCK: Rect = Rect {
        x: 400,
        y: 50,
        width: 280,
        height: 48,
    };
    const MENU: Rect = Rect {
        x: 500,
        y: 98,
        width: 150,
        height: 200,
    };
    const AREA: Rect = Rect {
        x: 100,
        y: 56,
        width: 1000,
        height: 794,
    };
    const OUTSIDE: (i32, i32) = (300, 60);

    /// A pointer that exists only here. Nothing ever moves the real one.
    #[derive(Clone, Default)]
    struct TestPointer(Arc<Mutex<State>>);

    #[derive(Default)]
    struct State {
        position: Option<(i32, i32)>,
        /// The area as Windows would tell it. Nothing means that it cannot be read.
        area: Option<Rect>,
        /// Everything that `set_area` was called with.
        changes: Vec<Option<Rect>>,
        refuses_area: bool,
        refuses_hook: bool,
        has_hook: bool,
        hooks_installed: usize,
        has_timer: bool,
    }

    const SCREEN: Rect = Rect {
        x: 0,
        y: 0,
        width: 2000,
        height: 1200,
    };

    impl Pointer for TestPointer {
        fn position(&self) -> Option<(i32, i32)> {
            self.state().position
        }

        fn area(&self) -> Option<Rect> {
            self.state().area
        }

        fn display(&self, _: i32, _: i32) -> Option<Rect> {
            Some(SCREEN)
        }

        fn set_area(&self, area: Option<Rect>) -> bool {
            let mut state = self.state();
            state.changes.push(area);
            if !state.refuses_area {
                state.area = Some(area.unwrap_or(SCREEN));
            }
            !state.refuses_area
        }

        fn set_hook(&mut self, on: bool) -> bool {
            let mut state = self.state();
            let has_hook = on && !state.refuses_hook;
            state.hooks_installed += usize::from(has_hook && !state.has_hook);
            state.has_hook = has_hook;
            has_hook
        }

        fn set_timer(&mut self, on: bool) {
            self.state().has_timer = on;
        }
    }

    impl TestPointer {
        fn at(position: (i32, i32)) -> TestPointer {
            let state = State {
                position: Some(position),
                area: Some(SCREEN),
                ..State::default()
            };
            TestPointer(Arc::new(Mutex::new(state)))
        }

        fn state(&self) -> MutexGuard<'_, State> {
            self.0.lock().unwrap()
        }

        fn go(&self, position: (i32, i32)) {
            self.state().position = Some(position);
        }

        fn changes(&self) -> Vec<Option<Rect>> {
            self.state().changes.clone()
        }
    }

    fn dock(regions: &[Rect]) -> Option<Guard> {
        Some(Guard {
            game: GAME,
            regions: regions.to_vec(),
            engages: true,
        })
    }

    /// A visible dock with the pointer in it.
    fn engaged() -> (TestPointer, Watch<TestPointer>) {
        let pointer = TestPointer::at(OUTSIDE);
        let mut watch = Watch::new(pointer.clone());
        watch.set(dock(&[DOCK, MENU]));
        pointer.go((450, 52));
        watch.moved(451, 51);
        assert_eq!(pointer.changes(), [Some(AREA)]);
        assert!(pointer.state().has_timer);
        (pointer, watch)
    }

    #[test]
    fn the_strip_at_the_top_edge_is_closed() {
        assert_eq!(below_top_edge(GAME), Some(AREA));
        let left_display = Rect {
            x: -1920,
            y: -10,
            width: 1920,
            height: 1080,
        };
        let expected = Rect {
            x: -1920,
            y: -4,
            width: 1920,
            height: 1074,
        };
        assert_eq!(below_top_edge(left_display), Some(expected));
        assert_eq!(below_top_edge(Rect { width: 0, ..GAME }), None);
        assert_eq!(below_top_edge(Rect { height: 6, ..GAME }), None);
    }

    #[test]
    fn the_pointer_is_kept_as_soon_as_it_enters_the_dock() {
        let pointer = TestPointer::at(OUTSIDE);
        let mut watch = Watch::new(pointer.clone());
        watch.set(dock(&[DOCK]));
        assert!(pointer.state().has_hook && !pointer.state().has_timer);
        watch.moved(350, 50);
        assert_eq!(
            pointer.changes(),
            [],
            "beside the dock, the edge belongs to the game"
        );
        // The message arrives before the pointer does.
        watch.moved(420, 50);
        assert_eq!(pointer.changes(), []);
        pointer.go((420, 50));
        watch.moved(425, 50);
        assert_eq!(pointer.changes(), [Some(AREA)]);
    }

    #[test]
    fn a_movement_beyond_the_screen_ends_at_its_edge() {
        let pointer = TestPointer::at(OUTSIDE);
        let mut watch = Watch::new(pointer.clone());
        watch.set(Some(Guard {
            game: SCREEN,
            regions: vec![Rect { y: 0, ..DOCK }],
            engages: true,
        }));
        watch.moved(450, -300);
        pointer.go((450, 0));
        watch.moved(450, -40);
        assert_eq!(pointer.changes().len(), 1);
        assert!(watch.area.is_some());
        pointer.go((450, 6));
        watch.moved(450, -200);
        assert_eq!(pointer.changes().len(), 1, "it is still kept");
        watch.moved(2500, -200);
        assert_eq!(pointer.changes().last(), Some(&None));
    }

    #[test]
    fn while_the_dock_has_the_keyboard_the_pointer_is_only_set_free() {
        let (pointer, mut watch) = engaged();
        let typing = Some(Guard {
            engages: false,
            ..dock(&[DOCK]).unwrap()
        });
        watch.set(typing.clone());
        watch.check();
        assert_eq!(pointer.changes(), [Some(AREA)], "it is still on the dock");
        pointer.go(OUTSIDE);
        watch.check();
        assert_eq!(pointer.changes(), [Some(AREA), None]);
        pointer.go((450, 52));
        watch.moved(450, 52);
        watch.set(typing);
        assert_eq!(pointer.changes().len(), 2);
        watch.set(dock(&[DOCK]));
        assert_eq!(pointer.changes().len(), 3, "the game is in front again");
    }

    #[test]
    fn a_pointer_that_rests_where_the_dock_appears_is_kept() {
        let pointer = TestPointer::at((450, 50));
        let mut watch = Watch::new(pointer.clone());
        watch.set(dock(&[DOCK]));
        assert_eq!(pointer.changes(), [Some(AREA)]);
    }

    #[test]
    fn old_news_never_keep_the_pointer() {
        let pointer = TestPointer::at(OUTSIDE);
        let mut watch = Watch::new(pointer.clone());
        watch.set(dock(&[DOCK]));
        watch.moved(450, 60);
        watch.check();
        assert_eq!(pointer.changes(), []);
        assert!(!pointer.state().has_timer);
    }

    #[test]
    fn a_dock_that_ends_above_the_closed_strip_keeps_nothing() {
        let pointer = TestPointer::at((450, 52));
        let mut watch = Watch::new(pointer.clone());
        watch.set(dock(&[Rect { height: 6, ..DOCK }]));
        watch.moved(450, 52);
        assert_eq!(
            pointer.changes(),
            [],
            "the pointer would land below the dock"
        );
        watch.set(dock(&[Rect { height: 7, ..DOCK }]));
        assert_eq!(pointer.changes(), [Some(AREA)]);
    }

    #[test]
    fn the_pointer_is_free_when_it_leaves_the_dock() {
        let (pointer, mut watch) = engaged();
        pointer.go((550, 200));
        watch.moved(551, 200);
        watch.check();
        assert_eq!(
            pointer.changes(),
            [Some(AREA)],
            "the menu belongs to the dock"
        );
        watch.moved(700, 200);
        assert_eq!(pointer.changes(), [Some(AREA), None]);
        assert!(!pointer.state().has_timer);
        watch.moved(701, 200);
        watch.check();
        assert_eq!(pointer.changes().len(), 2, "it is set free only once");
    }

    #[test]
    fn a_missed_exit_is_noticed() {
        let (pointer, mut watch) = engaged();
        watch.check();
        assert_eq!(pointer.changes().len(), 1);
        pointer.go(OUTSIDE);
        watch.check();
        assert_eq!(pointer.changes(), [Some(AREA), None]);
        // It does not lock out the next entry.
        pointer.go((450, 60));
        watch.moved(450, 60);
        assert_eq!(pointer.changes(), [Some(AREA), None, Some(AREA)]);
    }

    #[test]
    fn a_replaced_area_is_restored() {
        let (pointer, mut watch) = engaged();
        pointer.state().area = Some(GAME);
        watch.check();
        assert_eq!(pointer.state().area, Some(AREA));
        pointer.state().area = Some(SCREEN);
        watch.moved(452, 60);
        assert_eq!(pointer.state().area, Some(AREA));
        assert_eq!(pointer.changes(), [Some(AREA); 3]);
    }

    #[test]
    fn a_dock_that_changes_or_moves_is_followed() {
        let (pointer, mut watch) = engaged();
        watch.set(dock(&[DOCK, MENU]));
        assert_eq!(pointer.changes().len(), 1, "nothing has changed");
        assert_eq!(pointer.state().hooks_installed, 1);
        watch.set(dock(&[Rect { x: 600, ..DOCK }]));
        assert_eq!(
            pointer.changes(),
            [Some(AREA), None],
            "the dock left the pointer"
        );
        watch.set(dock(&[DOCK]));
        let moved = Rect { x: 140, ..GAME };
        watch.set(Some(Guard {
            game: moved,
            regions: vec![DOCK],
            engages: true,
        }));
        let expected = [
            Some(AREA),
            None,
            Some(AREA),
            None,
            Some(Rect { x: 140, ..AREA }),
        ];
        assert_eq!(pointer.changes(), expected);
    }

    #[test]
    fn a_hidden_dock_frees_the_pointer_and_needs_no_hook() {
        let (pointer, mut watch) = engaged();
        watch.set(None);
        assert_eq!(pointer.changes(), [Some(AREA), None]);
        assert!(!pointer.state().has_hook && !pointer.state().has_timer);
        watch.moved(450, 60);
        watch.check();
        assert_eq!(pointer.changes().len(), 2);
        watch.set(dock(&[DOCK]));
        assert_eq!(pointer.state().hooks_installed, 2);
        drop(watch);
        assert_eq!(pointer.changes().last(), Some(&None));
        assert!(!pointer.state().has_hook && !pointer.state().has_timer);
    }

    #[test]
    fn the_pointer_is_free_when_windows_fails() {
        let (pointer, mut watch) = engaged();
        pointer.state().position = None;
        watch.check();
        assert_eq!(pointer.changes(), [Some(AREA), None]);

        let (pointer, mut watch) = engaged();
        pointer.state().area = None;
        watch.check();
        assert_eq!(pointer.changes(), [Some(AREA), None]);

        let (pointer, mut watch) = engaged();
        pointer.state().area = Some(SCREEN);
        pointer.state().refuses_area = true;
        watch.check();
        assert_eq!(pointer.changes(), [Some(AREA), Some(AREA), None]);

        let pointer = TestPointer::at((450, 60));
        pointer.state().refuses_area = true;
        let mut watch = Watch::new(pointer.clone());
        watch.set(dock(&[DOCK]));
        assert_eq!(watch.area, None);
        assert!(!pointer.state().has_timer);
    }

    #[test]
    fn without_the_hook_the_timer_notices_the_pointer() {
        let pointer = TestPointer::at(OUTSIDE);
        pointer.state().refuses_hook = true;
        let mut watch = Watch::new(pointer.clone());
        watch.set(dock(&[DOCK]));
        assert!(pointer.state().has_timer);
        watch.check();
        assert_eq!(pointer.changes(), []);
        pointer.go((450, 50));
        watch.check();
        assert_eq!(pointer.changes(), [Some(AREA)]);
        pointer.go(OUTSIDE);
        watch.check();
        assert_eq!(pointer.changes(), [Some(AREA), None]);
        assert!(pointer.state().has_timer);
        watch.set(None);
        assert!(!pointer.state().has_timer);
    }

    fn wait_until(what: &str, is_true: impl Fn() -> bool) {
        let start = Instant::now();
        while !is_true() {
            assert!(start.elapsed() < Duration::from_secs(5), "{what}");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn the_thread_follows_the_dock_and_frees_the_pointer_at_the_end() {
        let pointer = TestPointer::at((450, 60));
        let guard = CursorGuard::with({
            let pointer = pointer.clone();
            || pointer
        });
        guard.set(dock(&[DOCK]));
        wait_until("the pointer is kept", || pointer.changes() == [Some(AREA)]);
        guard.set(None);
        wait_until("the pointer is free", || {
            pointer.changes().last() == Some(&None)
        });
        guard.set(dock(&[DOCK]));
        wait_until("the pointer is kept again", || pointer.changes().len() == 3);
        drop(guard);
        assert_eq!(pointer.changes(), [Some(AREA), None, Some(AREA), None]);
        assert!(!pointer.state().has_hook);
    }

    /// Behaves like `TestPointer` until it is asked for its position at this place.
    struct Trap(TestPointer);

    const TRAP: (i32, i32) = (666, 66);

    impl Pointer for Trap {
        fn position(&self) -> Option<(i32, i32)> {
            let position = self.0.position();
            assert_ne!(position, Some(TRAP), "this panic is part of a test");
            position
        }

        fn area(&self) -> Option<Rect> {
            self.0.area()
        }

        fn display(&self, x: i32, y: i32) -> Option<Rect> {
            self.0.display(x, y)
        }

        fn set_area(&self, area: Option<Rect>) -> bool {
            self.0.set_area(area)
        }

        fn set_hook(&mut self, on: bool) -> bool {
            self.0.set_hook(on)
        }

        fn set_timer(&mut self, on: bool) {
            self.0.set_timer(on);
        }
    }

    #[test]
    fn a_panic_frees_the_pointer() {
        let pointer = TestPointer::at((450, 60));
        let guard = CursorGuard::with({
            let pointer = pointer.clone();
            || Trap(pointer)
        });
        guard.set(dock(&[DOCK]));
        wait_until("the pointer is kept", || pointer.changes() == [Some(AREA)]);
        pointer.go(TRAP);
        guard.set(dock(&[DOCK, MENU]));
        wait_until("the pointer is free", || {
            pointer.changes() == [Some(AREA), None]
        });
        wait_until("the hook is removed", || !pointer.state().has_hook);
        guard.set(dock(&[DOCK]));
        drop(guard);
        assert_eq!(pointer.changes().len(), 2);
    }

    #[test]
    fn a_panic_during_a_mouse_message_ends_the_thread() {
        ON_MOVE.set(Some(Box::new(|_, _| {
            panic!("this panic is part of a test")
        })));
        let mouse = MSLLHOOKSTRUCT::default();
        let mut message = MSG::default();
        let has_message = unsafe {
            on_mouse(
                HC_ACTION as i32,
                WM_MOUSEMOVE as WPARAM,
                &raw const mouse as LPARAM,
            );
            PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0
        };
        ON_MOVE.set(None);
        assert!(has_message && message.message == WM_QUIT);
    }

    #[test]
    fn the_real_timer_runs_until_it_is_stopped() {
        let mut windows = Windows::default();
        let mut message = MSG::default();
        windows.set_timer(true);
        windows.set_timer(true);
        for _ in 0..3 {
            unsafe { GetMessageW(&mut message, null_mut(), 0, 0) };
            assert_eq!(message.message, WM_TIMER);
        }
        windows.set_timer(false);
        while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {}
        thread::sleep(Duration::from_millis(100));
        assert_eq!(
            unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) },
            0
        );
    }

    #[test]
    fn only_movements_are_passed_on() {
        let places = Rc::new(RefCell::new(Vec::new()));
        let seen = places.clone();
        ON_MOVE.set(Some(Box::new(move |x, y| seen.borrow_mut().push((x, y)))));
        let mut mouse = MSLLHOOKSTRUCT {
            pt: POINT { x: -5, y: 7 },
            ..Default::default()
        };
        let mut call = |code: i32, message: u32| {
            mouse.pt.x += 5;
            unsafe { on_mouse(code, message as WPARAM, &raw const mouse as LPARAM) };
        };
        call(HC_ACTION as i32, WM_MOUSEMOVE);
        call(HC_ACTION as i32, WM_MOUSEMOVE + 1);
        call(-1, WM_MOUSEMOVE);
        call(HC_ACTION as i32, WM_MOUSEMOVE);
        ON_MOVE.set(None);
        assert_eq!(*places.borrow(), [(0, 7), (15, 7)]);
    }
}
