//! Small things only Windows knows: the user's language, date format and folders, and the styles
//! of the gallery's own windows.

use std::cmp::Ordering;
use std::path::PathBuf;

use rune::Display;
use windows_sys::Win32::Foundation::{FILETIME, HWND, LPARAM, RECT, SYSTEMTIME};
use windows_sys::Win32::Globalization::{CompareStringEx, GetDateFormatEx};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowRect, GetWindowTextW, IDRETRY,
    MB_ICONINFORMATION, MB_RETRYCANCEL, MB_SETFOREGROUND, MessageBoxW, SPI_GETWORKAREA,
    SetWindowLongPtrW, SystemParametersInfoW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
};
use windows_sys::core::{BOOL, w};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The order of the user's language, not of character codes.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    let (wide_a, wide_b) = (wide(a), wide(b));
    // SAFETY: both strings are passed with their exact lengths; null selects the user's locale.
    let order = unsafe {
        CompareStringEx(
            std::ptr::null(),
            0,
            wide_a.as_ptr(),
            wide_a.len() as i32,
            wide_b.as_ptr(),
            wide_b.len() as i32,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    match order {
        1 => Ordering::Less,
        2 => Ordering::Equal,
        3 => Ordering::Greater,
        _ => a.cmp(b),
    }
}

/// A day such as "Nov 29, 2026", in the user's time zone.
pub fn format_date(ms: Option<i64>) -> String {
    let unknown = || "Not recorded".to_owned();
    let Some(ms) = ms.filter(|&ms| ms > 0) else {
        return unknown();
    };
    const FROM_1601_TO_1970_MS: u64 = 11_644_473_600_000;
    /* A file can name a day that Windows does not know any more. */
    let Some(ticks) = (ms.unsigned_abs() + FROM_1601_TO_1970_MS).checked_mul(10_000) else {
        return unknown();
    };
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let format: Vec<u16> = wide("MMM d, yyyy\0");
    let mut text = [0u16; 80];
    // SAFETY: every pointer refers to a local value of the right type; `text` has the given length.
    let length = unsafe {
        let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = std::mem::zeroed();
        if FileTimeToSystemTime(&file_time, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0
        {
            return unknown();
        }
        GetDateFormatEx(
            std::ptr::null(),
            0,
            &local,
            format.as_ptr(),
            text.as_mut_ptr(),
            text.len() as i32,
            std::ptr::null(),
        )
    };
    if length > 1 {
        String::from_utf16_lossy(&text[..length as usize - 1])
    } else {
        unknown()
    }
}

pub fn documents_folder() -> Option<PathBuf> {
    let mut path = std::ptr::null_mut();
    // SAFETY: Windows allocates `path`, which is read up to its terminator and then freed.
    unsafe {
        let result = SHGetKnownFolderPath(&FOLDERID_Documents, 0, std::ptr::null_mut(), &mut path);
        let folder = (result == 0 && !path.is_null()).then(|| {
            let length = (0..).take_while(|&at| *path.add(at) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(path, length))
        });
        CoTaskMemFree(path.cast());
        folder.map(PathBuf::from)
    }
}

/// This size, or as much of it as the main display has room for beside the taskbar. In points.
pub fn fitting_size((width, height): (f32, f32)) -> (f32, f32) {
    let mut area = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: Windows writes a rectangle to `area`, which is one.
    let (known, dpi) = unsafe {
        let known = SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0);
        (known != 0, GetDpiForSystem())
    };
    if !known {
        return (width, height);
    }
    let points = |pixels: i32| pixels as f32 * 96.0 / dpi as f32;
    (
        width.min(points(area.right - area.left)),
        height.min(points(area.bottom - area.top)),
    )
}

/// The display that shows most of a window.
pub fn display_of(hwnd: isize) -> Option<Display> {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: Windows accepts any window handle here; `rect` is a local value.
    if unsafe { GetWindowRect(hwnd as HWND, &mut rect) } == 0 {
        return None;
    }
    let edges = [rect.left, rect.top, rect.right, rect.bottom];
    display_with(&rune::displays(), edges).cloned()
}

/// The display that shows most of a rectangle `[left, top, right, bottom]` in physical pixels.
pub fn display_with(
    displays: &[Display],
    [left, top, right, bottom]: [i32; 4],
) -> Option<&Display> {
    let shared = |display: &Display| {
        let ((x, y), (width, height)) = (display.position, display.size);
        let across = right.min(x + width as i32) - left.max(x);
        let down = bottom.min(y + height as i32) - top.max(y);
        i64::from(across.max(0)) * i64::from(down.max(0))
    };
    displays.iter().max_by_key(|display| shared(display))
}

/// Whether a place on the desktop, in physical pixels, is on one of the displays.
pub fn is_on_display(displays: &[Display], x: i32, y: i32) -> bool {
    displays.iter().any(|display| {
        let ((left, top), (width, height)) = (display.position, display.size);
        (left..left + width as i32).contains(&x) && (top..top + height as i32).contains(&y)
    })
}

/// Shows a message before there is a window. True if the user wants to try again.
pub fn ask_to_retry(message: &str) -> bool {
    let (message, title) = (wide(&format!("{message}\0")), w!("CK3 Character Gallery"));
    // SAFETY: both strings end with a zero.
    let answer = unsafe {
        let style = MB_RETRYCANCEL | MB_ICONINFORMATION | MB_SETFOREGROUND;
        MessageBoxW(std::ptr::null_mut(), message.as_ptr(), title, style)
    };
    answer == IDRETRY
}

/// The gallery's own window with this title. All of them belong to one thread.
pub fn own_window(title: &str) -> Option<HWND> {
    struct Search {
        title: Vec<u16>,
        found: Option<HWND>,
    }
    unsafe extern "system" fn look(hwnd: HWND, search: LPARAM) -> BOOL {
        let mut title = [0u16; 64];
        // SAFETY: `search` is the pointer from below, which is valid during the call.
        unsafe {
            let search = &mut *(search as *mut Search);
            let length = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
            if title[..length as usize] == search.title {
                search.found = Some(hwnd);
            }
            search.found.is_none().into()
        }
    }
    let mut search = Search {
        title: wide(title),
        found: None,
    };
    // SAFETY: the function above only runs during this call.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(look), &raw mut search as LPARAM) };
    search.found
}

/// Adds and removes extended window styles.
fn change_style(hwnd: HWND, add: u32, remove: u32) {
    // SAFETY: reads and changes flags of one of our own windows.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let wanted = (style | add as isize) & !(remove as isize);
        if wanted != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted);
        }
    }
}

/// Decides whether a click on this window gives it the keyboard.
pub fn set_takes_keyboard(hwnd: HWND, takes: bool) {
    let (add, remove) = if takes {
        (0, WS_EX_NOACTIVATE)
    } else {
        (WS_EX_NOACTIVATE, 0)
    };
    change_style(hwnd, add, remove);
}

/// Prepares a window over the game: it is nothing to switch to with Alt+Tab, and a click on it
/// leaves the keyboard with the game. False while there is no such window yet.
pub fn settle_overlay(title: &str) -> bool {
    let window = own_window(title);
    if let Some(hwnd) = window {
        change_style(hwnd, WS_EX_NOACTIVATE, WS_EX_APPWINDOW);
    }
    window.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_sort_as_people_expect() {
        assert_eq!(compare_names("Ælfgifu", "Zoe"), Ordering::Less);
        assert_eq!(compare_names("astrid", "Astrid"), Ordering::Less);
        assert_eq!(compare_names("Björn", "Björn"), Ordering::Equal);
    }

    #[test]
    fn dates_name_the_day() {
        assert!(format_date(Some(1_795_953_105_000)).contains("2026"));
        assert_eq!(format_date(None), "Not recorded");
        for ms in [2_000_000_000_000_000, 8_640_000_000_000_000, i64::MAX] {
            assert_eq!(format_date(Some(ms)), "Not recorded");
        }
    }
}
