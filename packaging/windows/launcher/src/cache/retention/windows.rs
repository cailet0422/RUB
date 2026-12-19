//! Keep the exact inspected NTFS objects open through deletion. Never grant
//! write/delete sharing on files, including the executable and plugin scanner.

use crate::invalid;
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::size_of_val;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows_sys::Win32::Foundation::{ERROR_HANDLE_EOF, GENERIC_READ, GENERIC_WRITE};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_FORCE_IMAGE_SECTION_CHECK,
    FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_FLAG_SEQUENTIAL_SCAN, FILE_SHARE_READ, FILE_SHARE_WRITE, FileDispositionInfoEx,
    FileStreamInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
    SetFileInformationByHandle,
};

pub(super) struct Held {
    pub(super) file: File,
    directory: bool,
}

impl Held {
    pub(super) fn open(path: &Path, directory: bool) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        if directory {
            // Allow enumeration while prohibiting directory swaps.
            options
                .access_mode(GENERIC_READ | DELETE)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
        } else {
            // Request write access (without writing) since a mapped executable
            // may still have an image section after its loader handle closes.
            options
                .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
                .share_mode(0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_SEQUENTIAL_SCAN);
        }
        let file = options.open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the owned File keeps the handle live and info is writable.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
            || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || (!directory && info.nNumberOfLinks != 1)
            || !plain_stream(&file, directory)
        {
            return Err(invalid("Unexpected links or streams in cached runtime"));
        }
        Ok(Self { file, directory })
    }

    pub(super) fn delete(self) -> io::Result<()> {
        let info = FILE_DISPOSITION_INFO_EX {
            Flags: if self.directory {
                FILE_DISPOSITION_FLAG_DELETE
            } else {
                FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_FORCE_IMAGE_SECTION_CHECK
            },
        };
        // SAFETY: the handle is exclusively retained through the call.
        // The class and length correspond to FILE_DISPOSITION_INFO_EX.
        // Unsupported filesystems fail closed. POSIX unlink semantics are off.
        let result = unsafe {
            SetFileInformationByHandle(
                self.file.as_raw_handle(),
                FileDispositionInfoEx,
                (&raw const info).cast(),
                size_of_val(&info) as u32,
            )
        };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

// FILE_STREAM_INFO has a trailing variable-length name. Reserve room only
// for the default stream. Long names, additional streams and errors all veto
// cleanup so user data in alternate NTFS streams cannot be discarded.
#[repr(C)]
#[derive(Default)]
struct Streams {
    next: u32,
    name_bytes: u32,
    size: i64,
    allocation_size: i64,
    name: [u16; 8],
}

fn plain_stream(file: &File, directory: bool) -> bool {
    let mut info = Streams::default();
    // SAFETY: the aligned FILE_STREAM_INFO buffer lives for the whole call,
    // and the API is given its exact writable extent.
    let result = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStreamInfo,
            (&raw mut info).cast(),
            size_of_val(&info) as u32,
        )
    };
    if directory {
        // NTFS directories have no unnamed data stream. A directory with
        // no streams is reported as EOF, including on some successful calls.
        return info.name_bytes == 0
            && info.next == 0
            && (result != 0
                || io::Error::last_os_error().raw_os_error() == Some(ERROR_HANDLE_EOF as i32));
    }
    result != 0
        && info.next == 0
        && info.name_bytes == 14
        && info.name[..7].iter().copied().eq("::$DATA".encode_utf16())
}
