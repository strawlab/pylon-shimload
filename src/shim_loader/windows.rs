//! Windows loader policy for the shim and its imported DLLs.

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use libloading::os::windows::{
    LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, Library,
};
use windows_sys::Win32::System::LibraryLoader::{AddDllDirectory, RemoveDllDirectory};
use windows_sys::Win32::UI::Shell::{CSIDL_PROGRAM_FILES, SHGetFolderPathW};

use crate::PylonError;

fn shim_file(path: &Path) -> std::io::Result<PathBuf> {
    if path.is_absolute() {
        // LoadLibraryEx needs backslashes. This replaces forward slashes and
        // does not access the file system.
        return std::path::absolute(path);
    }
    if path.file_name() == Some(path.as_os_str()) {
        return Ok(std::env::current_exe()?.with_file_name(path));
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "give an absolute shim path or a file name beside the executable",
    ))
}

// Use the system's Program Files directory. Never infer trusted directories
// from PATH or the working directory.
fn program_files() -> Option<PathBuf> {
    let mut path = [0u16; 260];
    // SAFETY: SHGetFolderPathW requires a writable MAX_PATH-sized buffer.
    let result = unsafe {
        SHGetFolderPathW(
            null_mut(),
            CSIDL_PROGRAM_FILES as i32,
            null_mut(),
            0,
            path.as_mut_ptr(),
        )
    };
    if result != 0 {
        return None;
    }
    let len = path.iter().position(|&c| c == 0)?;
    let dir = PathBuf::from(OsString::from_wide(&path[..len]));
    dir.is_absolute().then_some(dir)
}

struct Directory(*mut std::ffi::c_void);

impl Directory {
    fn add(path: PathBuf) -> Option<Self> {
        if !path.is_dir() {
            return None;
        }
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: this is a null-terminated absolute path, valid for the call.
        let cookie = unsafe { AddDllDirectory(wide.as_ptr()) };
        if cookie.is_null() {
            None
        } else {
            Some(Self(cookie))
        }
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        // SAFETY: this guard uniquely owns a successful registration.
        unsafe { RemoveDllDirectory(self.0) };
    }
}

pub(super) fn open(path: &OsStr) -> Result<libloading::Library, PylonError> {
    let file = shim_file(Path::new(path)).map_err(|source| PylonError::DlOpenFailed {
        path: path.to_owned(),
        source: std::sync::Arc::new(source),
    })?;

    // AddDllDirectory is process-wide. Limit these registrations to the
    // import resolution call, without changing the process's default policy.
    let _runtime_dirs = program_files().map(|root| {
        ["pylon", "pylon 7"]
            .map(|product| Directory::add(root.join("Basler").join(product).join(r"Runtime\x64")))
    });
    let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS;
    // SAFETY: the application must trust the selected shim and the directories
    // it registers. These flags exclude the ordinary current-directory and
    // PATH search for dependencies. Never retry with unrestricted flags.
    unsafe { Library::load_with_flags(&file, flags) }
        .map(Into::into)
        .map_err(|err| super::open_error(file.as_os_str(), err))
}
