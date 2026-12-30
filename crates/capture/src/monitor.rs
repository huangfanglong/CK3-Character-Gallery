use std::cell::Cell;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use windows_sys::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, GetMessageW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, KillTimer, MSG, OBJID_WINDOW,
    PostThreadMessageW, SetForegroundWindow, SetTimer, WINEVENT_OUTOFCONTEXT, WM_APP, WM_QUIT,
    WM_TIMER,
};

use crate::geometry::Rect;
use crate::win::{PhysicalPixels, Placement, rect};

const GAME: &str = "ck3.exe";

/// Milliseconds after which the window is checked even if Windows reported nothing.
const CHECK_INTERVAL: u32 = 1500;

/// The message with which the hooks ask their own thread for a check.
const CHECK: u32 = WM_APP;

/// The game while its window is in front of all others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub hwnd: isize,
    pub pid: u32,
    /// The complete path of the running program.
    pub executable: String,
    /// The visible window with its title bar and borders.
    pub frame: Rect,
    /// The game's own picture.
    pub client: Rect,
}

/// Follows the game's window until it is dropped.
pub struct Monitor {
    thread_id: u32,
    is_stopped: Arc<AtomicBool>,
    current: Arc<Mutex<Option<Game>>>,
}

impl Monitor {
    /// Reports from a thread of its own when the game comes to the front, moves, changes its size
    /// or leaves the front. If it is already there, that is the first report.
    pub fn start(on_change: impl Fn(Option<Game>) + Send + 'static) -> Result<Monitor, String> {
        Monitor::start_for(GAME, on_change)
    }

    /// The same for a program with another file name.
    pub fn start_for(
        program: &str,
        on_change: impl Fn(Option<Game>) + Send + 'static,
    ) -> Result<Monitor, String> {
        let program = program.to_owned();
        // SAFETY: there may be no window in front, but `game_in` accepts that as well.
        let look = move || game_in(unsafe { GetForegroundWindow() }, &program);
        Monitor::with(look, on_change)
    }

    fn with(
        look: impl Fn() -> Option<Game> + Send + 'static,
        on_change: impl Fn(Option<Game>) + Send + 'static,
    ) -> Result<Monitor, String> {
        let current = Arc::<Mutex<Option<Game>>>::default();
        let is_stopped = Arc::new(AtomicBool::new(false));
        let (ready, started) = mpsc::channel();
        let (shared_current, stopped) = (current.clone(), is_stopped.clone());
        thread::spawn(move || {
            let report = |game| {
                if !stopped.load(Ordering::Relaxed) {
                    on_change(game);
                }
            };
            watch(&ready, || update(&shared_current, look(), report));
        });
        let hooks_failed = "Windows foreground event hooks could not be installed.";
        let thread_id = started.recv().ok().flatten().ok_or(hooks_failed)?;
        Ok(Monitor {
            thread_id,
            is_stopped,
            current,
        })
    }

    /// The game, if it is in front.
    pub fn current(&self) -> Option<Game> {
        lock(&self.current).clone()
    }

    /// The window in front at this very moment, whatever it is. While one takes the place of
    /// another, there can be none.
    pub fn front(&self) -> Option<isize> {
        // SAFETY: only asks for the handle.
        let hwnd = unsafe { GetForegroundWindow() };
        (!hwnd.is_null()).then_some(hwnd as isize)
    }

    /// Brings a window to the front. Windows allows this while one of our own is there.
    pub fn restore_focus(&self, hwnd: isize) -> bool {
        // SAFETY: Windows checks the handle.
        unsafe { SetForegroundWindow(hwnd as HWND) != 0 }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.is_stopped.store(true, Ordering::Relaxed);
        // SAFETY: ends the message loop. If the thread is gone, nothing happens.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
    }
}

fn lock(current: &Mutex<Option<Game>>) -> MutexGuard<'_, Option<Game>> {
    current.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps the new state and reports it if anything is different. Returns the game's window.
fn update(
    current: &Mutex<Option<Game>>,
    game: Option<Game>,
    report: impl Fn(Option<Game>),
) -> Option<isize> {
    let hwnd = game.as_ref().map(|game| game.hwnd);
    let is_new = *lock(current) != game;
    if is_new {
        lock(current).clone_from(&game);
        report(game);
    }
    hwnd
}

thread_local! {
    /// The game's window. Windows reports the movements of all windows.
    static FOLLOWED: Cell<Option<isize>> = const { Cell::new(None) };
}

/// Calls `check` at the start, whenever it may have a new result, and from time to time. It
/// returns the window whose movements matter. Sends the number of this thread when it is ready,
/// or nothing if it cannot work.
fn watch(ready: &Sender<Option<u32>>, check: impl Fn() -> Option<isize>) {
    let _pixels = PhysicalPixels::enter();
    let hooks = [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_LOCATIONCHANGE].map(EventHook::install);
    if hooks.iter().any(Option::is_none) {
        let _ = ready.send(None);
        return;
    }
    // SAFETY: a timer without a window belongs to this thread.
    let timer = unsafe { SetTimer(null_mut(), 0, CHECK_INTERVAL, None) };
    // SAFETY: always works.
    let _ = ready.send(Some(unsafe { GetCurrentThreadId() }));
    FOLLOWED.set(check());
    let mut message = MSG::default();
    // SAFETY: `message` is a valid place. The hooks are called while this waits.
    while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
        if matches!(message.message, CHECK | WM_TIMER) {
            FOLLOWED.set(check());
        }
    }
    // SAFETY: the timer is from this thread.
    unsafe { KillTimer(null_mut(), timer) };
}

struct EventHook(HWINEVENTHOOK);

impl EventHook {
    fn install(event: u32) -> Option<EventHook> {
        // SAFETY: the function has the right type and stays valid. Windows calls it on this
        // thread, not in the other programs.
        let hook = unsafe {
            SetWinEventHook(
                event,
                event,
                null_mut(),
                Some(on_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        (!hook.is_null()).then_some(EventHook(hook))
    }
}

impl Drop for EventHook {
    fn drop(&mut self) {
        // SAFETY: the hook was installed by this thread.
        unsafe { UnhookWinEvent(self.0) };
    }
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let has_moved = object == OBJID_WINDOW && FOLLOWED.get() == Some(hwnd as isize);
    if event == EVENT_SYSTEM_FOREGROUND || has_moved {
        // SAFETY: sends a message without data to this very thread.
        unsafe { PostThreadMessageW(GetCurrentThreadId(), CHECK, 0, 0) };
    }
}

/// Describes a window if it can be seen and belongs to the program.
fn game_in(hwnd: HWND, program: &str) -> Option<Game> {
    let mut pid = 0;
    // SAFETY: `pid` is a valid place, and Windows checks the handle.
    let is_shown = unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
        IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0
    };
    if !is_shown {
        return None;
    }
    let executable = executable(pid)?;
    if !Path::new(&executable)
        .file_name()?
        .eq_ignore_ascii_case(program)
    {
        return None;
    }
    let is_real = |rect: &Rect| rect.width > 0 && rect.height > 0;
    let place = Placement::of(hwnd)?;
    let frame = visible_frame(hwnd)
        .filter(is_real)
        .or(Some(place.window).filter(is_real))?;
    let client = Some(place.client).filter(is_real).unwrap_or(frame);
    Some(Game {
        hwnd: hwnd as isize,
        pid,
        executable,
        frame,
        client,
    })
}

fn executable(pid: u32) -> Option<String> {
    let mut path = vec![0; 32_768];
    let mut length = path.len() as u32;
    // SAFETY: the process is closed again, and `length` tells how much room `path` has.
    let found = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let path = path.as_mut_ptr();
        let found = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, path, &mut length);
        CloseHandle(process);
        found != 0
    };
    found.then(|| String::from_utf16_lossy(&path[..length as usize]))
}

/// The visible window with its title bar and borders, and the game's own picture in it.
pub fn window_and_picture(hwnd: isize) -> Option<(Rect, Rect)> {
    let _pixels = PhysicalPixels::enter();
    let hwnd = hwnd as HWND;
    let Placement { window, client } = Placement::of(hwnd)?;
    Some((visible_frame(hwnd).unwrap_or(window), client))
}

/// The window without the invisible borders for resizing.
fn visible_frame(hwnd: HWND) -> Option<Rect> {
    let mut frame = RECT::default();
    let (data, size) = ((&raw mut frame).cast(), size_of::<RECT>() as u32);
    // SAFETY: `frame` has the type and size that belong to this attribute.
    let result =
        unsafe { DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS as u32, data, size) };
    (result == 0).then(|| rect(frame))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::window::{TestWindow, corners, create, wide};
    use std::cell::RefCell;
    use std::time::Duration;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyWindow, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SetParent, ShowWindow, WS_VISIBLE,
    };

    fn game(hwnd: isize, x: i32) -> Game {
        let place = Rect {
            x,
            y: 0,
            width: 1920,
            height: 1080,
        };
        Game {
            hwnd,
            pid: 7,
            executable: r"C:\Games\ck3.exe".into(),
            frame: place,
            client: place,
        }
    }

    #[test]
    fn only_changes_are_reported() {
        let current = Mutex::default();
        let reports = RefCell::new(Vec::new());
        let update = |state: Option<Game>| {
            super::update(&current, state, |game| {
                assert_eq!(*lock(&current), game, "the new state is already known");
                reports.borrow_mut().push(game);
            })
        };
        assert_eq!(update(None), None);
        assert_eq!(
            *reports.borrow(),
            [],
            "without the game, there is nothing to tell"
        );
        assert_eq!(update(Some(game(1, 0))), Some(1));
        assert_eq!(update(Some(game(1, 0))), Some(1));
        assert_eq!(update(Some(game(1, 50))), Some(1));
        assert_eq!(update(Some(game(2, 50))), Some(2));
        assert_eq!(update(None), None);
        assert_eq!(update(None), None);
        let expected = [Some(game(1, 0)), Some(game(1, 50)), Some(game(2, 50)), None];
        assert_eq!(*reports.borrow(), expected);
    }

    #[test]
    fn a_window_is_found_by_the_name_of_its_program() {
        let path = std::env::current_exe().unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        let window = TestWindow::open("Test", 800, 600, corners);
        let hwnd = window.hwnd as HWND;
        let game = game_in(hwnd, &name.to_uppercase()).expect("the window belongs to this program");
        assert_eq!((game.hwnd, game.pid), (window.hwnd, std::process::id()));
        assert_eq!(Path::new(&game.executable).file_name(), path.file_name());
        assert_eq!((game.client.width, game.client.height), (800, 600));
        let (frame, client) = (game.frame, game.client);
        assert!(
            frame.contains(client.x, client.y),
            "{frame:?} is around {client:?}"
        );
        assert!(frame.right() >= client.right() && frame.bottom() >= client.bottom());
        assert!(frame.y < client.y, "there is a title bar");
        assert!(game_in(hwnd, "ck3.exe").is_none());
        assert!(game_in(null_mut(), name).is_none());

        window.move_to(170, 100);
        let moved = game_in(hwnd, name).unwrap();
        let expected = Rect {
            x: client.x + 50,
            y: client.y + 20,
            ..client
        };
        assert_eq!(moved.client, expected);

        for (hide, name_of_state) in [(SW_MINIMIZE, "minimized"), (SW_HIDE, "hidden")] {
            window.run(move |hwnd| unsafe { ShowWindow(hwnd, hide) });
            assert!(game_in(hwnd, name).is_none(), "{name_of_state}");
            window.run(|hwnd| unsafe { ShowWindow(hwnd, SW_RESTORE) });
            assert!(game_in(hwnd, name).is_some());
        }
    }

    #[test]
    fn a_window_is_measured_even_if_its_visible_part_is_unknown() {
        let window = TestWindow::open("Test", 400, 300, corners);
        let (whole, picture) = window_and_picture(window.hwnd).unwrap();
        assert_eq!((picture.width, picture.height), (400, 300));
        assert!(whole.width >= 400 && whole.height > 300, "{whole:?}");
        // Windows only knows the visible part of windows that are not inside another one.
        let (known, measured, place) = window.run(|hwnd| unsafe {
            let inner = create(&wide("Inside"), WS_VISIBLE, 100, 50);
            SetParent(inner, hwnd);
            let place = Placement::of(inner).unwrap();
            let measured = window_and_picture(inner as isize);
            let known = visible_frame(inner);
            DestroyWindow(inner);
            (known, measured, place)
        });
        assert_eq!(known, None);
        assert_eq!(measured, Some((place.window, place.client)));
        assert_eq!(window_and_picture(0), None);
    }

    #[test]
    fn a_moving_window_is_noticed_at_once() {
        let window = TestWindow::open("Test", 400, 300, corners);
        let hwnd = window.hwnd;
        let (ready, started) = mpsc::channel();
        let (places, seen) = mpsc::channel();
        // Windows reports only what happens on the desktop of the thread.
        let watcher = window.spawn(move || {
            watch(&ready, || {
                places.send(Placement::of(hwnd as HWND)?.window.x).unwrap();
                Some(hwnd)
            });
        });
        let thread_id = started.recv().unwrap().expect("the hooks are installed");
        // The timer alone would need several seconds for this.
        let patience = Duration::from_millis(CHECK_INTERVAL.into()) / 3;
        for x in [10, 20, 30, 40, 50] {
            window.move_to(x, 0);
            while seen
                .recv_timeout(patience)
                .expect("the movement is reported")
                != x
            {}
        }
        unsafe { PostThreadMessageW(thread_id, WM_QUIT, 0, 0) };
        watcher.join().unwrap();
    }

    #[test]
    fn a_monitor_reports_until_it_is_dropped() {
        const PATIENCE: Duration = Duration::from_secs(10);
        let state = Arc::new(Mutex::new(Some(game(1, 0))));
        let (reports, reported) = mpsc::channel();
        let monitor = Monitor::with(
            {
                let state = state.clone();
                move || state.lock().unwrap().clone()
            },
            move |game| reports.send(game).unwrap(),
        )
        .unwrap();
        assert_eq!(reported.recv_timeout(PATIENCE), Ok(Some(game(1, 0))));
        assert_eq!(monitor.current(), Some(game(1, 0)));
        // Windows knows nothing about this change, but it is checked from time to time.
        *state.lock().unwrap() = None;
        assert_eq!(reported.recv_timeout(PATIENCE), Ok(None));
        assert_eq!(monitor.current(), None);
        assert!(!monitor.restore_focus(0), "there is no such window");
        drop(monitor);
        // The thread ends, and with it the channel.
        let end = reported.recv_timeout(PATIENCE);
        assert_eq!(end, Err(mpsc::RecvTimeoutError::Disconnected));
    }
}
