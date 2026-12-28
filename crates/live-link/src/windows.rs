//! The Windows calls: opening the game, reading and writing its memory, and finding Documents.

use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HANDLE, HMODULE};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOCACHE, PAGE_READWRITE,
    PAGE_WRITECOMBINE, PAGE_WRITECOPY, VirtualQueryEx,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32EnumProcessModules, K32GetModuleBaseNameW, K32GetModuleInformation, K32QueryWorkingSetEx,
    MODULEINFO, PSAPI_WORKING_SET_EX_INFORMATION,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};

use crate::Game;
use crate::error::Result;
use crate::process::{Access, PAGE, Process, Region};

struct WindowsProcess {
    handle: OwnedHandle,
    base: u64,
    size: u64,
}

/// Opens the game after checking that the process still runs the expected `ck3.exe`.
pub(crate) fn open(game: &Game, access: Access) -> Result<Box<dyn Process>> {
    let read = PROCESS_VM_READ | PROCESS_QUERY_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION;
    let (rights, refused) = match access {
        Access::Read => (
            read,
            "CK3 could not be opened for read-only DNA access. Check Windows permissions.",
        ),
        Access::Write => (
            read | PROCESS_VM_WRITE | PROCESS_VM_OPERATION,
            "CK3 could not be opened for the confirmed DNA write. Check Windows permissions.",
        ),
    };
    // SAFETY: The call takes no pointers. A handle that is not null belongs to this function.
    let handle = unsafe {
        let handle = OpenProcess(rights, 0, game.pid);
        if handle.is_null() {
            return Err(refused.into());
        }
        OwnedHandle::from_raw_handle(handle)
    };
    let process = handle.as_raw_handle();
    if executable_path(process).as_deref() != Some(&*game.executable.to_lowercase()) {
        return Err("The CK3 process changed. Focus its window and try again.".into());
    }
    let module = main_module(process).ok_or("CK3’s executable module is unavailable.")?;
    if !module_name(process, module).ends_with("ck3.exe") {
        return Err("CK3’s module identity could not be verified.".into());
    }
    let (base, size) = module_bounds(process, module)
        .ok_or("CK3’s executable image bounds could not be verified.")?;
    Ok(Box::new(WindowsProcess { handle, base, size }))
}

/// In lower case, because Windows ignores case in paths.
fn executable_path(process: HANDLE) -> Option<String> {
    let mut path = vec![0; 32768];
    let mut length = path.len() as u32;
    // SAFETY: `path` has room for `length` characters.
    let known = unsafe {
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut length)
    };
    (known != 0).then(|| String::from_utf16_lossy(&path[..length as usize]).to_lowercase())
}

/// The first module of a process is its executable.
fn main_module(process: HANDLE) -> Option<HMODULE> {
    let mut module = null_mut();
    let mut needed = 0;
    // SAFETY: `module` has room for the one module that the size announces.
    let listed = unsafe {
        K32EnumProcessModules(
            process,
            &mut module,
            size_of::<HMODULE>() as u32,
            &mut needed,
        )
    };
    (listed != 0 && !module.is_null()).then_some(module)
}

fn module_name(process: HANDLE, module: HMODULE) -> String {
    let mut name = [0; 260];
    // SAFETY: `name` has room for the announced number of characters.
    let length =
        unsafe { K32GetModuleBaseNameW(process, module, name.as_mut_ptr(), name.len() as u32) };
    String::from_utf16_lossy(&name[..length as usize]).to_lowercase()
}

fn module_bounds(process: HANDLE, module: HMODULE) -> Option<(u64, u64)> {
    let mut info = MODULEINFO::default();
    // SAFETY: `info` has the announced size.
    let known = unsafe {
        K32GetModuleInformation(process, module, &mut info, size_of::<MODULEINFO>() as u32)
    };
    let (base, size) = (info.lpBaseOfDll as u64, u64::from(info.SizeOfImage));
    (known != 0 && base != 0 && size != 0).then_some((base, size))
}

impl Process for WindowsProcess {
    fn base(&self) -> u64 {
        self.base
    }

    fn size(&self) -> u64 {
        self.size
    }

    fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
        let mut count = 0;
        // SAFETY: `buffer` has room for all bytes. Windows checks the address in the other process.
        let complete = unsafe {
            ReadProcessMemory(
                self.handle.as_raw_handle(),
                address as *const c_void,
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &mut count,
            )
        };
        complete != 0 && count == buffer.len()
    }

    fn write(&self, address: u64, bytes: &[u8]) -> bool {
        let mut count = 0;
        // SAFETY: `bytes` holds all bytes. Windows checks the address in the other process.
        let complete = unsafe {
            WriteProcessMemory(
                self.handle.as_raw_handle(),
                address as *const c_void,
                bytes.as_ptr().cast(),
                bytes.len(),
                &mut count,
            )
        };
        complete != 0 && count == bytes.len()
    }

    fn region(&self, address: u64) -> Option<Region> {
        // The graphics driver keeps textures in memory of these kinds, often more than the game's
        // own objects need, and reading it takes minutes.
        const NOT_FOR_OBJECTS: u32 = PAGE_GUARD | PAGE_NOCACHE | PAGE_WRITECOMBINE;
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: `info` has the announced size.
        let known = unsafe {
            VirtualQueryEx(
                self.handle.as_raw_handle(),
                address as *const c_void,
                &mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        (known != 0).then_some(Region {
            base: info.BaseAddress as u64,
            size: info.RegionSize as u64,
            private: info.State == MEM_COMMIT
                && info.Type == MEM_PRIVATE
                && matches!(info.Protect & 0xff, PAGE_READWRITE | PAGE_WRITECOPY)
                && info.Protect & NOT_FOR_OBJECTS == 0,
        })
    }

    fn in_ram(&self, address: u64, count: usize) -> Vec<bool> {
        let page = |index| PSAPI_WORKING_SET_EX_INFORMATION {
            VirtualAddress: (address + index * PAGE as u64) as *mut c_void,
            ..Default::default()
        };
        let mut pages: Vec<_> = (0..count as u64).map(page).collect();
        let size = size_of_val(pages.as_slice()) as u32;
        // SAFETY: `pages` has the announced size. Windows only looks its addresses up.
        let known = unsafe {
            K32QueryWorkingSetEx(self.handle.as_raw_handle(), pages.as_mut_ptr().cast(), size)
        };
        // SAFETY: every value of the flags is valid. The lowest one says that the page is in RAM.
        let is_in_ram = |page: &PSAPI_WORKING_SET_EX_INFORMATION| unsafe {
            known != 0 && page.VirtualAttributes.Flags & 1 != 0
        };
        pages.iter().map(is_in_ram).collect()
    }
}

/// The user's Documents folder, which OneDrive or the user may have moved out of the profile.
pub(crate) fn documents_folder() -> Option<PathBuf> {
    let mut path = null_mut();
    // SAFETY: On success `path` is a null-terminated string. It has to be freed in every case.
    unsafe {
        let result = SHGetKnownFolderPath(&FOLDERID_Documents, 0, null_mut(), &mut path);
        let folder = (result == 0 && !path.is_null()).then(|| {
            let length = (0..).take_while(|&at| *path.add(at) != 0).count();
            OsString::from_wide(std::slice::from_raw_parts(path, length)).into()
        });
        CoTaskMemFree(path.cast());
        folder
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs;
    use std::io::{BufRead, BufReader, Read, stdin};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::ptr::null;

    use windows_sys::Win32::System::Memory::{MEM_RESERVE, VirtualAlloc};
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    use super::*;
    use crate::process::{Memory, find_instances};
    use crate::simulation::{RUNNING, TestFolder};

    const PLAYS_THE_GAME: &str = "LIVE_LINK_TEST_PLAYS_THE_GAME";
    const UNUSED: usize = 256 * 1024 * 1024;

    fn allocate(size: usize, protection: u32) -> *mut u64 {
        let memory = unsafe { VirtualAlloc(null(), size, MEM_RESERVE | MEM_COMMIT, protection) };
        assert!(!memory.is_null());
        memory.cast()
    }

    /// How many bytes of the other process are in RAM.
    fn ram_of(child: &Child) -> usize {
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let known = unsafe { K32GetProcessMemoryInfo(child.as_raw_handle(), &mut counters, size) };
        assert_ne!(known, 0);
        counters.WorkingSetSize
    }

    /// Runs as the other process of the test below: it shows where its memory is, waits until its
    /// input ends, and checks what was written there meanwhile.
    #[test]
    fn plays_the_game() {
        if env::var_os(PLAYS_THE_GAME).is_none() {
            return;
        }
        let mark = 0x1234_5678_9abc_def0 ^ u64::from(std::process::id());
        let mut memory = vec![0; 0x4000];
        memory[0x1000..0x1008].copy_from_slice(&mark.to_le_bytes());
        let memory = std::hint::black_box(memory);
        // Memory like that of textures, and memory that was asked for but never used.
        let texture = allocate(PAGE, PAGE_READWRITE | PAGE_WRITECOMBINE);
        unsafe { texture.write_volatile(mark) };
        allocate(UNUSED, PAGE_READWRITE);
        println!("texture={}", texture as u64);
        println!("memory={}", memory.as_ptr() as u64);
        stdin().read_to_end(&mut Vec::new()).unwrap();
        assert_eq!(std::hint::black_box(&memory)[0x2000..0x2004], [1, 2, 3, 4]);
    }

    #[test]
    fn reads_searches_and_writes_another_process() {
        let folder = TestFolder::new();
        let executable = folder.path("ck3.exe");
        fs::copy(env::current_exe().unwrap(), &executable).unwrap();
        let mut child = Command::new(&executable)
            .args(["--exact", "windows::tests::plays_the_game", "--nocapture"])
            .env(PLAYS_THE_GAME, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut place = |name: &str| {
            let address = lines.find_map(|line| {
                let line = line.unwrap();
                let (_, address) = line.split_once(name)?;
                Some(address.parse::<u64>().unwrap())
            });
            address.unwrap()
        };
        let (texture, address) = (place("texture="), place("memory="));
        let game = |pid, path: &std::path::Path| Game {
            pid,
            executable: path.to_str().unwrap().to_uppercase(),
        };
        let refusal = |game: &Game| open(game, Access::Read).err().unwrap().to_string();
        assert!(refusal(&game(child.id(), &folder.path("other/ck3.exe"))).contains("changed"));
        assert!(refusal(&game(std::process::id(), &executable)).contains("process changed"));

        let game = game(child.id(), &executable);
        let process = open(&game, Access::Read).unwrap();
        let memory = Memory::new(&*process, &RUNNING);
        let header = memory.bytes(process.base(), 0x40).unwrap();
        assert_eq!(header, fs::read(&executable).unwrap()[..0x40]);
        assert!(process.size() > 0x1000);
        assert!(
            memory
                .bytes(process.base() + process.size(), 0x1000_0000)
                .is_err()
        );
        let mark = memory.words::<1>(address + 0x1000).unwrap()[0];
        let before = ram_of(&child);
        let [found, other] = find_instances(&memory, [mark, !mark]).unwrap();
        assert!(found.contains(&(address + 0x1000)), "{found:x?}");
        assert!(other.is_empty());
        assert!(!found.contains(&texture), "no object is there");
        let fetched = ram_of(&child).saturating_sub(before);
        assert!(fetched < UNUSED / 10, "{fetched} bytes came into the RAM");
        assert!(
            !process.write(address + 0x2000, &[1, 2, 3, 4]),
            "it was opened for reading"
        );

        let process = open(&game, Access::Write).unwrap();
        assert!(process.write(address + 0x2000, &[1, 2, 3, 4]));
        let mut written = [0; 5];
        assert!(process.read(address + 0x2000, &mut written));
        assert_eq!(written, [1, 2, 3, 4, 0]);
        assert!(!process.write(0x1000, &[1]), "nothing can be there");
        drop(child.stdin.take());
        assert!(
            child.wait().unwrap().success(),
            "the other process sees the change"
        );
    }

    #[test]
    fn knows_where_documents_are() {
        assert!(documents_folder().unwrap().is_absolute());
    }
}
