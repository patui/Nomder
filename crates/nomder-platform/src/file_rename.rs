//! Windows support for moving an already verified file handle without replacement.
use rune_win32::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_INFO_BY_HANDLE_CLASS,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle,
    SetFileInformationByHandle,
};
use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io,
    mem::{offset_of, size_of},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
};

pub fn for_move(path: &Path) -> io::Result<File> {
    // Keep the original entry stable against other renames while this handle
    // lives. Inspect a newly inserted reparse point itself, not its target.
    OpenOptions::new()
        .access_mode(DELETE | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

pub fn identity(file: &File) -> io::Result<(u64, u64)> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle remains alive and info is writable for its full ABI size.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        u64::from(info.dwVolumeSerialNumber),
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

pub fn move_no_replace(file: &File, _old: &Path, destination: &Path) -> io::Result<()> {
    const FILE_RENAME_INFO_CLASS: FILE_INFO_BY_HANDLE_CLASS = 3;
    // FILE_RENAME_INFO has a union for ReplaceIfExists/Flags and a variable
    // trailing WCHAR array. A zeroed union refuses replacement.
    #[repr(C)]
    struct Header {
        flags: u32,
        root: *mut c_void,
        length: u32,
        name: [u16; 1],
    }

    let wide = destination.as_os_str().encode_wide().collect::<Vec<_>>();
    let bytes = wide
        .len()
        .checked_mul(size_of::<u16>())
        .ok_or_else(too_long)?;
    let name_offset = offset_of!(Header, name);
    let length = name_offset
        .checked_add(bytes)
        .and_then(|n| n.checked_add(size_of::<u16>()))
        .ok_or_else(too_long)?
        .max(size_of::<Header>());
    let buffer_size = u32::try_from(length).map_err(|_| too_long())?;
    let name_size = u32::try_from(bytes).map_err(|_| too_long())?;

    // Use pointer-aligned storage for the HEADER. A zeroed tail NUL-terminates
    // the filename; its counted Win32 byte length excludes that terminator.
    let mut data = vec![0usize; length.div_ceil(size_of::<usize>())];
    let p = data.as_mut_ptr().cast::<Header>();
    // SAFETY: storage meets the ABI's alignment/size; wide is disjoint and
    // fits within its tail. The borrowed handle and data live through the call.
    unsafe {
        (*p).length = name_size;
        std::ptr::copy_nonoverlapping(
            wide.as_ptr(),
            data.as_mut_ptr()
                .cast::<u8>()
                .add(name_offset)
                .cast::<u16>(),
            wide.len(),
        );
        if SetFileInformationByHandle(
            file.as_raw_handle(),
            FILE_RENAME_INFO_CLASS,
            p.cast(),
            buffer_size,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn too_long() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "Filename too long.")
}
