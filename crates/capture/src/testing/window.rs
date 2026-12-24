//! A real window that nobody sees, because it is on a desktop of its own that is never shown.

use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{GENERIC_ALL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush, DeleteDC,
    DeleteObject, EndPaint, FillRect, GdiFlush, HDC, InvalidateRect, PAINTSTRUCT, SRCCOPY,
    SelectObject, UpdateWindow,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, HDESK, SetThreadDesktop,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    MSG, PostThreadMessageW, RegisterClassW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetTimer, SetWindowPos, WINDOW_STYLE, WM_APP, WM_ERASEBKGND, WM_PAINT, WM_QUIT, WM_TIMER,
    WNDCLASSW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows_sys::core::w;

use crate::geometry::Rect;
use crate::win::PhysicalPixels;

const STYLE: WINDOW_STYLE = WS_OVERLAPPEDWINDOW;
const RUN: u32 = WM_APP;

type Action = Box<dyn FnOnce(HWND) + Send>;
type Paint = Box<dyn Fn(&Painter)>;

/// The colors that `corners` paints, as a picture contains them.
pub const CORNERS: [[u8; 4]; 4] = [
    [200, 30, 40, 255],
    [40, 160, 60, 255],
    [30, 60, 200, 255],
    [220, 210, 190, 255],
];

pub struct Painter {
    dc: HDC,
    pub width: i32,
    pub height: i32,
}

impl Painter {
    pub fn fill(&self, area: Rect, [red, green, blue, _]: [u8; 4]) {
        let color = u32::from_le_bytes([red, green, blue, 0]);
        let area = RECT {
            left: area.x,
            top: area.y,
            right: area.right(),
            bottom: area.bottom(),
        };
        unsafe {
            let brush = CreateSolidBrush(color);
            FillRect(self.dc, &area, brush);
            DeleteObject(brush);
        }
    }
}

/// Paints each quarter of the window in one of the colors above.
pub fn corners(painter: &Painter) {
    let (width, height) = (painter.width / 2, painter.height / 2);
    for (color, (x, y)) in CORNERS.into_iter().zip([(0, 0), (1, 0), (0, 1), (1, 1)]) {
        painter.fill(
            Rect {
                x: x * width,
                y: y * height,
                width,
                height,
            },
            color,
        );
    }
}

/// Windows makes no window larger than the screen, which has only 1024 x 768 pixels on GitHub.
pub struct TestWindow {
    pub hwnd: isize,
    actions: Sender<Action>,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
    desktop: isize,
}

impl TestWindow {
    /// Opens a window with title bar and borders around a picture of the given size, which is
    /// painted again and again.
    pub fn open(
        title: &str,
        width: i32,
        height: i32,
        paint: impl Fn(&Painter) + Send + 'static,
    ) -> TestWindow {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = wide(&format!("capture-tests-{}-{number}", std::process::id()));
        let desktop =
            unsafe { CreateDesktopW(name.as_ptr(), null(), null(), 0, GENERIC_ALL, null()) };
        assert!(!desktop.is_null(), "no desktop for the test window");
        let desktop = desktop as isize;
        let (actions, new_actions) = mpsc::channel::<Action>();
        let (ready, opened) = mpsc::channel();
        let title = wide(title);
        let thread = thread::spawn(move || unsafe {
            assert_ne!(
                SetThreadDesktop(desktop as HDESK),
                0,
                "the test window would be visible"
            );
            let _pixels = PhysicalPixels::enter();
            PAINT.set(Some(Box::new(paint)));
            let hwnd = create(&title, STYLE | WS_VISIBLE, width, height);
            UpdateWindow(hwnd);
            GdiFlush();
            SetTimer(hwnd, 1, 10, None);
            ready.send((hwnd as isize, GetCurrentThreadId())).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                if message.message == RUN && message.hwnd.is_null() {
                    new_actions.try_iter().for_each(|action| action(hwnd));
                }
                DispatchMessageW(&message);
            }
            DestroyWindow(hwnd);
        });
        let (hwnd, thread_id) = opened.recv().expect("the test window opens");
        TestWindow {
            hwnd,
            actions,
            thread_id,
            thread: Some(thread),
            desktop,
        }
    }

    /// Runs something on the thread of the window, which is on the invisible desktop.
    pub fn run<T: Send + 'static>(&self, action: impl FnOnce(HWND) -> T + Send + 'static) -> T {
        let (done, result) = mpsc::channel();
        self.actions
            .send(Box::new(move |hwnd| done.send(action(hwnd)).unwrap()))
            .unwrap();
        unsafe { PostThreadMessageW(self.thread_id, RUN, 0, 0) };
        result.recv().expect("the action runs")
    }

    /// Runs something on a new thread that is on the invisible desktop as well.
    pub fn spawn<T: Send + 'static>(
        &self,
        action: impl FnOnce() -> T + Send + 'static,
    ) -> JoinHandle<T> {
        let desktop = self.desktop;
        thread::spawn(move || {
            assert_ne!(unsafe { SetThreadDesktop(desktop as HDESK) }, 0);
            action()
        })
    }

    pub fn move_to(&self, x: i32, y: i32) {
        self.run(move |hwnd| unsafe {
            let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(hwnd, null_mut(), x, y, 0, 0, flags);
        });
    }

    /// Gives the picture inside the window another size.
    pub fn resize(&self, width: i32, height: i32) {
        self.run(move |hwnd| unsafe {
            let (width, height) = outer_size(STYLE, width, height);
            let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(hwnd, null_mut(), 0, 0, width, height, flags);
            UpdateWindow(hwnd);
        });
    }

    pub fn close(&mut self) {
        if let Some(thread) = self.thread.take() {
            unsafe {
                PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
                thread.join().unwrap();
                CloseDesktop(self.desktop as HDESK);
            }
        }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        self.close();
    }
}

/// Creates another window on the desktop of this thread.
pub fn create(title: &[u16], style: WINDOW_STYLE, width: i32, height: i32) -> HWND {
    let name = w!("capture-test-window");
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            lpszClassName: name,
            ..Default::default()
        };
        RegisterClassW(&class);
        let (width, height) = outer_size(style, width, height);
        let title = title.as_ptr();
        let (none, x, y) = (null_mut(), 120, 80);
        let hwnd = CreateWindowExW(
            0,
            name,
            title,
            style,
            x,
            y,
            width,
            height,
            none,
            none,
            none,
            null(),
        );
        assert!(!hwnd.is_null(), "no test window");
        hwnd
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn outer_size(style: WINDOW_STYLE, width: i32, height: i32) -> (i32, i32) {
    let mut area = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    unsafe { AdjustWindowRectExForDpi(&mut area, style, 0, 0, GetDpiForSystem()) };
    (area.right - area.left, area.bottom - area.top)
}

thread_local! {
    static PAINT: RefCell<Option<Paint>> = const { RefCell::new(None) };
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_TIMER => {
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                // Painted out of sight first, so that no picture shows only a part of it.
                let (mut state, mut area) = (PAINTSTRUCT::default(), RECT::default());
                let window = BeginPaint(hwnd, &mut state);
                GetClientRect(hwnd, &mut area);
                let (width, height) = (area.right, area.bottom);
                let dc = CreateCompatibleDC(window);
                let bitmap = CreateCompatibleBitmap(window, width, height);
                let previous = SelectObject(dc, bitmap);
                PAINT.with_borrow(|paint| paint.as_ref().unwrap()(&Painter { dc, width, height }));
                BitBlt(window, 0, 0, width, height, dc, 0, 0, SRCCOPY);
                SelectObject(dc, previous);
                DeleteObject(bitmap);
                DeleteDC(dc);
                EndPaint(hwnd, &state);
                0
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}
