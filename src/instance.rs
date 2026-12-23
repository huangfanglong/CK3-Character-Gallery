//! Only one gallery at a time. Every open gallery saves the whole archive, so a second one would
//! overwrite what the first one added.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::ptr::null;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, GetLastError, HANDLE, HWND, LPARAM, WAIT_ABANDONED,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetPropW, IsIconic, IsWindowVisible, SW_RESTORE, SetForegroundWindow,
    SetPropW, ShowWindow,
};
use windows_sys::core::{BOOL, w};

/// How long a new gallery waits for one that is still closing or still starting.
const PATIENCE: Duration = Duration::from_secs(30);
const PAUSE: Duration = Duration::from_millis(100);

/// Windows frees this as soon as the program ends, however it ends.
#[allow(dead_code)]
pub struct Instance {
    lock: HANDLE,
    name: Vec<u16>,
}

fn name(data_dir: &Path) -> Vec<u16> {
    let mut hasher = DefaultHasher::new();
    data_dir.to_string_lossy().to_lowercase().hash(&mut hasher);
    format!("Bloodline-{:016x}\0", hasher.finish())
        .encode_utf16()
        .collect()
}

/// Takes the lock, unless another gallery has it.
fn lock(name: &[u16]) -> Option<HANDLE> {
    // SAFETY: `name` ends with a zero, and the handle is only used if there is one.
    unsafe {
        let lock = CreateMutexW(null(), 0, name.as_ptr());
        if lock.is_null() {
            /* The lock of a gallery that runs as administrator is out of reach for this one. Any
            other reason, such as too little memory, says nothing about another gallery. Then
            opening without a lock is better than never opening at all. */
            return (GetLastError() != ERROR_ACCESS_DENIED).then_some(lock);
        }
        if matches!(WaitForSingleObject(lock, 0), WAIT_OBJECT_0 | WAIT_ABANDONED) {
            return Some(lock);
        }
        CloseHandle(lock);
        None
    }
}

impl Instance {
    /// The right to open the archive in this folder. If another gallery has it, that one comes
    /// to the front instead. One that is still saving its last change is waited for.
    pub fn claim(data_dir: &Path) -> Option<Instance> {
        let name = name(data_dir);
        let mut waited = Duration::ZERO;
        loop {
            if let Some(lock) = lock(&name) {
                return Some(Instance { lock, name });
            }
            if show_window(&name) || waited >= PATIENCE {
                return None;
            }
            std::thread::sleep(PAUSE);
            waited += PAUSE;
        }
    }

    /// Marks the gallery's window, so that a second start finds it.
    pub fn mark_window(&self, hwnd: isize) {
        // SAFETY: `name` ends with a zero. The value only has to be different from zero.
        unsafe { SetPropW(hwnd as HWND, self.name.as_ptr(), 1 as HANDLE) };
    }
}

/// Whether version 3 or 4 is open. They were built with Electron and do not know this lock.
pub fn is_older_version_open() -> bool {
    let titles = [
        w!("The Bloodline Index"),
        w!("Bloodline — Character Archive"),
    ];
    titles.into_iter().any(|title| {
        // SAFETY: both strings end with a zero.
        let window = unsafe { FindWindowW(w!("Chrome_WidgetWin_1"), title) };
        !window.is_null()
    })
}

/// Brings the window with this mark to the front. False if there is none.
fn show_window(name: &[u16]) -> bool {
    struct Search<'a> {
        name: &'a [u16],
        found: bool,
    }
    unsafe extern "system" fn look(hwnd: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` is the pointer from below, which nothing else uses meanwhile.
        unsafe {
            let search = &mut *(search as *mut Search);
            /* A gallery that is closing has hidden its window already. */
            if GetPropW(hwnd, search.name.as_ptr()).is_null() || IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            search.found = true;
            /* This returns a maximized window at full size, unlike showing it normally. */
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
            0
        }
    }
    let mut search = Search { name, found: false };
    // SAFETY: the function above only runs during this call.
    unsafe { EnumWindows(Some(look), &raw mut search as LPARAM) };
    search.found
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Security::{
        ACL, ACL_REVISION, InitializeAcl, InitializeSecurityDescriptor, SECURITY_ATTRIBUTES,
        SECURITY_DESCRIPTOR, SetSecurityDescriptorDacl,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow};

    use super::*;

    fn folder(name: &str) -> Vec<u16> {
        super::name(Path::new(&format!("{name}-{}", std::process::id())))
    }

    #[test]
    fn only_one_gallery_gets_the_lock() {
        let name = folder("one");
        let first = lock(&name).unwrap();
        let second = name.clone();
        let refused = std::thread::spawn(move || lock(&second).is_none());
        assert!(refused.join().unwrap());
        // SAFETY: the handle is ours and not used afterwards.
        unsafe { CloseHandle(first) };
        let name = name.clone();
        let free = std::thread::spawn(move || lock(&name).is_some());
        assert!(free.join().unwrap());
    }

    /// Windows gives nobody but administrators access to what they create.
    #[test]
    fn a_lock_out_of_reach_belongs_to_somebody() {
        let name = folder("administrator");
        // SAFETY: the structures outlive the calls that read them.
        let locked = unsafe {
            let mut nobody: ACL = std::mem::zeroed();
            InitializeAcl(&mut nobody, size_of::<ACL>() as u32, ACL_REVISION);
            let mut descriptor: SECURITY_DESCRIPTOR = std::mem::zeroed();
            let descriptor = (&raw mut descriptor).cast();
            InitializeSecurityDescriptor(descriptor, 1);
            SetSecurityDescriptorDacl(descriptor, 1, &nobody, 0);
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            CreateMutexW(&attributes, 0, name.as_ptr())
        };
        assert!(!locked.is_null());
        assert!(lock(&name).is_none());
        // SAFETY: the handle is ours and not used afterwards.
        unsafe { CloseHandle(locked) };
        assert!(lock(&name).is_some());
    }

    #[test]
    fn a_window_that_is_hidden_already_is_not_shown_again() {
        let name = folder("closing");
        // SAFETY: a plain window that never becomes visible, with the mark of a gallery.
        unsafe {
            let (kind, none) = (w!("STATIC"), std::ptr::null_mut());
            let hidden = CreateWindowExW(0, kind, null(), 0, 0, 0, 9, 9, none, none, none, null());
            assert!(!hidden.is_null());
            SetPropW(hidden, name.as_ptr(), 1 as HANDLE);
            assert!(!show_window(&name));
            DestroyWindow(hidden);
        }
    }
}
