// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr;

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_DIRECTORY_FILE, FILE_INFORMATION_CLASS, FILE_NON_DIRECTORY_FILE, FILE_OPEN,
    FILE_OPEN_IF, FILE_OPEN_REPARSE_POINT, FILE_RENAME_INFORMATION, FILE_RENAME_INFORMATION_0,
    FILE_RENAME_POSIX_SEMANTICS, FILE_RENAME_REPLACE_IF_EXISTS, FILE_SYNCHRONOUS_IO_NONALERT,
    FILE_WRITE_THROUGH, FileRenameInformation, FileRenameInformationEx, NtCreateFile,
    NtSetInformationFile,
};
use windows_sys::Win32::Foundation::{
    OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE, RtlNtStatusToDosError, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FILE_TYPE_DISK,
    GetFileType, SYNCHRONIZE,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

use super::{Access, invalid, validate_type, walk};

const SHARE: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
const INSPECT_RIGHTS: u32 = FILE_READ_ATTRIBUTES | SYNCHRONIZE;
const TRAVERSE_RIGHTS: u32 = FILE_TRAVERSE | INSPECT_RIGHTS;
const DIRECTORY_RIGHTS: u32 = FILE_GENERIC_READ | FILE_TRAVERSE;

pub(super) fn open_root(path: &Path) -> io::Result<File> {
    let mut components = path.components();
    let (Some(Component::Prefix(prefix)), Some(Component::RootDir)) =
        (components.next(), components.next())
    else {
        return Err(invalid("invalid Windows grant"));
    };
    let mut volume = PathBuf::from(prefix.as_os_str());
    volume.push(r"\");
    let handle = OpenOptions::new()
        .access_mode(TRAVERSE_RIGHTS)
        .share_mode(SHARE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(volume)?;
    verify(&handle, Access::Traverse, true)?;
    walk(&handle, components.as_path(), Access::Traverse)
}

// Match ordinary and verbatim drive/UNC prefixes without resolving names.
pub(super) fn relative_to(path: &Path, root: &Path) -> Option<PathBuf> {
    if let Ok(relative) = path.strip_prefix(root) {
        return Some(relative.to_path_buf());
    }
    let mut path = path.components();
    let mut root = root.components();
    let (Some(Component::Prefix(path_prefix)), Some(Component::Prefix(root_prefix))) =
        (path.next(), root.next())
    else {
        return None;
    };
    let same = match (path_prefix.kind(), root_prefix.kind()) {
        (Prefix::Disk(a) | Prefix::VerbatimDisk(a), Prefix::Disk(b) | Prefix::VerbatimDisk(b)) => {
            a == b
        }
        (
            Prefix::UNC(a, b) | Prefix::VerbatimUNC(a, b),
            Prefix::UNC(c, d) | Prefix::VerbatimUNC(c, d),
        ) => a == c && b == d,
        _ => false,
    };
    if same {
        path.as_path()
            .strip_prefix(root.as_path())
            .ok()
            .map(Path::to_path_buf)
    } else {
        None
    }
}

fn verify_disk(file: &File) -> io::Result<()> {
    // SAFETY: the File owns the live handle for this synchronous query.
    if unsafe { GetFileType(file.as_raw_handle()) } != FILE_TYPE_DISK {
        return Err(invalid("not a disk file"));
    }
    Ok(())
}

fn verify(file: &File, access: Access, no_follow: bool) -> io::Result<()> {
    verify_disk(file)?;
    if no_follow && file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "reparse points are refused",
        ));
    }
    validate_type(file, access)
}

pub(super) fn open_relative(parent: &File, name: &OsStr, access: Access) -> io::Result<File> {
    let (rights, disposition, kind) = match access {
        Access::Read => (FILE_GENERIC_READ, FILE_OPEN, FILE_NON_DIRECTORY_FILE),
        Access::Directory => (DIRECTORY_RIGHTS, FILE_OPEN, FILE_DIRECTORY_FILE),
        Access::Traverse => (TRAVERSE_RIGHTS, FILE_OPEN, FILE_DIRECTORY_FILE),
        Access::Inspect => (INSPECT_RIGHTS, FILE_OPEN, 0),
        Access::Write => (
            FILE_GENERIC_READ | FILE_GENERIC_WRITE,
            FILE_OPEN_IF,
            FILE_NON_DIRECTORY_FILE,
        ),
        Access::CreateNew => (
            FILE_GENERIC_WRITE | FILE_GENERIC_READ,
            FILE_CREATE,
            FILE_NON_DIRECTORY_FILE,
        ),
    };
    let file = open_native(parent, name, rights, disposition, kind, OBJ_DONT_REPARSE)?;
    verify(&file, access, true)?;
    Ok(file)
}

/// Create `name` exclusively. Windows has no permission bits to apply.
pub(super) fn create_file(parent: &File, name: &OsStr, _mode: Option<u32>) -> io::Result<File> {
    open_relative(parent, name, Access::CreateNew)
}

fn open_native(
    parent: &File,
    name: &OsStr,
    rights: u32,
    disposition: u32,
    kind: u32,
    object_flags: u32,
) -> io::Result<File> {
    if name == "." || name == ".." {
        return Err(invalid("invalid relative Windows filename"));
    }
    let mut name: Vec<u16> = name.encode_wide().collect();
    if name.iter().any(|unit| matches!(*unit, 0 | 47 | 58 | 92)) {
        return Err(invalid("invalid relative Windows filename"));
    }
    let length = u16::try_from(name.len().saturating_mul(2)).map_err(io::Error::other)?;
    let unicode = UNICODE_STRING {
        Length: length,
        MaximumLength: length,
        Buffer: name.as_mut_ptr(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: u32::try_from(std::mem::size_of::<OBJECT_ATTRIBUTES>())
            .map_err(io::Error::other)?,
        RootDirectory: parent.as_raw_handle(),
        ObjectName: &unicode,
        Attributes: OBJ_CASE_INSENSITIVE | object_flags,
        ..Default::default()
    };
    let mut status = IO_STATUS_BLOCK::default();
    let mut handle = ptr::null_mut();
    // SAFETY: all input buffers and output storage remain live for the
    // synchronous call. The parent owns a valid directory handle.
    let result = unsafe {
        NtCreateFile(
            &mut handle,
            rights,
            &attributes,
            &mut status,
            ptr::null(),
            FILE_ATTRIBUTE_NORMAL,
            SHARE,
            disposition,
            kind | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            ptr::null(),
            0,
        )
    };
    if result < 0 {
        // SAFETY: converts an NTSTATUS value without accessing memory.
        let error = unsafe { RtlNtStatusToDosError(result) };
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    // SAFETY: success transfers ownership of the new handle to this File.
    let file = unsafe { File::from_raw_handle(handle) };
    Ok(file)
}

fn validate_disk_path(path: &Path) -> io::Result<()> {
    let absolute = std::path::absolute(path)?;
    if let Some(Component::Prefix(prefix)) = absolute.components().next() {
        match prefix.kind() {
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) => {}
            Prefix::Verbatim(volume) if volume.to_string_lossy().starts_with("Volume{") => {}
            Prefix::UNC(_, share) | Prefix::VerbatimUNC(_, share)
                if !share.eq_ignore_ascii_case("pipe")
                    && !share.eq_ignore_ascii_case("mailslot") => {}
            _ => return Err(invalid("not a disk path")),
        }
    }
    Ok(())
}

pub(super) fn open_unconfined(path: &Path, access: Access) -> io::Result<File> {
    validate_disk_path(path)?;
    if access != Access::CreateNew {
        match path.metadata() {
            Ok(metadata)
                if !metadata.is_file()
                    && !(matches!(
                        access,
                        Access::Directory | Access::Traverse | Access::Inspect
                    ) && metadata.is_dir()) =>
            {
                return Err(invalid("not the requested regular file or directory"));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound && access == Access::Write => {}
            Err(error) => return Err(error),
        }
    }
    let mut options = OpenOptions::new();
    options.read(true).share_mode(SHARE);
    match access {
        Access::Read => {}
        Access::Directory => {
            options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        }
        Access::Traverse => {
            options
                .access_mode(TRAVERSE_RIGHTS)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        }
        Access::Inspect => {
            options
                .access_mode(INSPECT_RIGHTS)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        }
        Access::Write => {
            options.write(true).create(true);
        }
        Access::CreateNew => {
            options.write(true).create_new(true);
        }
    }
    let file = options.open(path)?;
    verify(&file, access, false)?;
    Ok(file)
}

pub(super) fn create_directory(parent: &File, name: &OsStr) -> io::Result<File> {
    let directory = open_native(
        parent,
        name,
        TRAVERSE_RIGHTS,
        FILE_CREATE,
        FILE_DIRECTORY_FILE,
        OBJ_DONT_REPARSE,
    )?;
    verify(&directory, Access::Traverse, true)?;
    Ok(directory)
}

pub(super) fn rename_file(
    from: &File,
    from_name: &OsStr,
    to: &File,
    to_name: &OsStr,
) -> io::Result<()> {
    rename_file_with_replace(from, from_name, to, to_name, true)
}

pub(super) fn rename_file_no_replace(
    from: &File,
    from_name: &OsStr,
    to: &File,
    to_name: &OsStr,
) -> io::Result<()> {
    rename_file_with_replace(from, from_name, to, to_name, false)
}

fn rename_file_with_replace(
    from: &File,
    from_name: &OsStr,
    to: &File,
    to_name: &OsStr,
    replace_if_exists: bool,
) -> io::Result<()> {
    let source = open_native(
        from,
        from_name,
        FILE_GENERIC_READ | DELETE,
        FILE_OPEN,
        FILE_NON_DIRECTORY_FILE | FILE_WRITE_THROUGH,
        OBJ_DONT_REPARSE,
    )?;
    verify(&source, Access::Read, true)?;
    match open_relative(to, to_name, Access::Read) {
        Ok(_) if !replace_if_exists => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "target already exists",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let name: Vec<u16> = to_name.encode_wide().collect();
    if name.iter().any(|unit| matches!(*unit, 0 | 47 | 58 | 92)) {
        return Err(invalid("invalid relative Windows filename"));
    }
    if replace_if_exists {
        // POSIX semantics replace a destination that a reader holds open,
        // as `std::fs::rename` does for a standalone process.
        let posix = set_rename_information(
            &source,
            to,
            &name,
            FileRenameInformationEx,
            FILE_RENAME_INFORMATION_0 {
                Flags: FILE_RENAME_REPLACE_IF_EXISTS | FILE_RENAME_POSIX_SEMANTICS,
            },
        );
        match posix {
            // Older systems and some filesystems know only the plain rename.
            Err(error) if matches!(error.raw_os_error(), Some(1 | 50 | 87)) => {}
            result => return result,
        }
    }
    set_rename_information(
        &source,
        to,
        &name,
        FileRenameInformation,
        FILE_RENAME_INFORMATION_0 {
            ReplaceIfExists: replace_if_exists,
        },
    )
}

/// Rename the open `source` to `name` in the directory `to`.
fn set_rename_information(
    source: &File,
    to: &File,
    name: &[u16],
    class: FILE_INFORMATION_CLASS,
    options: FILE_RENAME_INFORMATION_0,
) -> io::Result<()> {
    let name_offset = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
    let bytes = name_offset + name.len() * 2;
    let length = u32::try_from(bytes).map_err(io::Error::other)?;
    // Use aligned, zeroed storage for the variable-length native structure.
    let mut buffer = vec![
        0u64;
        bytes
            .max(std::mem::size_of::<FILE_RENAME_INFORMATION>())
            .div_ceil(8)
    ];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    let mut status = IO_STATUS_BLOCK::default();
    // SAFETY: the aligned buffer holds the fixed header and the full UTF-16
    // name. Both directory handles and all buffers remain live for the call.
    let result = unsafe {
        (*info).Anonymous = options;
        (*info).RootDirectory = to.as_raw_handle();
        (*info).FileNameLength = u32::try_from(name.len() * 2).map_err(io::Error::other)?;
        ptr::copy_nonoverlapping(
            name.as_ptr(),
            buffer
                .as_mut_ptr()
                .cast::<u8>()
                .add(name_offset)
                .cast::<u16>(),
            name.len(),
        );
        NtSetInformationFile(
            source.as_raw_handle(),
            &mut status,
            info.cast(),
            length,
            class,
        )
    };
    nt_result(result)
}

fn encode_wide_no_nul(path: &Path) -> io::Result<Vec<u16>> {
    let mut wide = Vec::new();
    for unit in path.as_os_str().encode_wide() {
        if unit == 0 {
            return Err(invalid("path contains interior NUL"));
        }
        wide.push(unit);
    }
    wide.push(0);
    Ok(wide)
}

pub(super) fn rename_unconfined(from: &Path, to: &Path) -> io::Result<()> {
    rename_unconfined_with_replace(from, to, true)
}

pub(super) fn rename_unconfined_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    rename_unconfined_with_replace(from, to, false)
}

fn rename_unconfined_with_replace(
    from: &Path,
    to: &Path,
    replace_if_exists: bool,
) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let from = encode_wide_no_nul(from)?;
    let to = encode_wide_no_nul(to)?;
    let flags = if replace_if_exists {
        MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH
    } else {
        MOVEFILE_WRITE_THROUGH
    };
    // SAFETY: both UTF-16 strings are NUL-terminated without interior NULs and live for the call.
    let result = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) };
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn nt_result(result: i32) -> io::Result<()> {
    if result < 0 {
        // SAFETY: converts an NTSTATUS value without accessing memory.
        Err(io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(result) } as i32,
        ))
    } else {
        Ok(())
    }
}

pub(super) fn remove_entry(parent: &File, name: &OsStr, directory: bool) -> io::Result<()> {
    use windows_sys::Wdk::Storage::FileSystem::{
        FILE_DISPOSITION_DELETE, FILE_DISPOSITION_IGNORE_READONLY_ATTRIBUTE,
        FILE_DISPOSITION_INFORMATION_EX, FILE_DISPOSITION_POSIX_SEMANTICS,
        FileDispositionInformationEx, NtSetInformationFile,
    };

    // The parent is pinned and name is a single component. Opening the
    // final reparse point itself permits removing a link without entering it.
    let kind = if directory { FILE_DIRECTORY_FILE } else { 0 };
    let file = open_native(parent, name, INSPECT_RIGHTS | DELETE, FILE_OPEN, kind, 0)?;
    verify_disk(&file)?;
    let metadata = file.metadata()?;
    let reparse = metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
    if directory != (metadata.is_dir() && !reparse) {
        return Err(invalid("not the requested directory entry"));
    }
    let info = FILE_DISPOSITION_INFORMATION_EX {
        Flags: FILE_DISPOSITION_DELETE
            | FILE_DISPOSITION_POSIX_SEMANTICS
            | FILE_DISPOSITION_IGNORE_READONLY_ATTRIBUTE,
    };
    let mut status = IO_STATUS_BLOCK::default();
    // SAFETY: the file and fixed-size input and output structures remain
    // valid for the synchronous call.
    let result = unsafe {
        NtSetInformationFile(
            file.as_raw_handle(),
            &mut status,
            (&raw const info).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFORMATION_EX>() as u32,
            FileDispositionInformationEx,
        )
    };
    nt_result(result)
}

pub(super) fn reopen_directory(directory: &File) -> io::Result<File> {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::ReOpenFile;

    // SAFETY: the directory owns a valid disk handle. ReOpenFile returns a
    // separate file object for that directory with the requested rights.
    let handle = unsafe {
        ReOpenFile(
            directory.as_raw_handle(),
            DIRECTORY_RIGHTS,
            SHARE,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: ReOpenFile succeeded and transfers ownership of this handle.
    let directory = unsafe { File::from_raw_handle(handle) };
    verify(&directory, Access::Directory, true)?;
    Ok(directory)
}

pub(super) fn read_entries(directory: &File) -> io::Result<Vec<super::DirectoryEntry>> {
    use super::{DirectoryEntry, EntryKind};
    use windows_sys::Win32::Foundation::ERROR_NO_MORE_FILES;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ID_BOTH_DIR_INFO, FileIdBothDirectoryInfo,
        FileIdBothDirectoryRestartInfo, GetFileInformationByHandleEx,
    };

    let directory = reopen_directory(directory)?;
    let mut buffer = vec![0u64; 8192];
    let capacity = buffer.len() * 8;
    let mut entries = Vec::new();
    let mut class = FileIdBothDirectoryRestartInfo;
    loop {
        // SAFETY: the aligned writable buffer holds capacity bytes; the
        // directory handle remains live for the synchronous query.
        let result = unsafe {
            GetFileInformationByHandleEx(
                directory.as_raw_handle(),
                class,
                buffer.as_mut_ptr().cast(),
                capacity as u32,
            )
        };
        if result == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                return Ok(entries);
            }
            return Err(error);
        }
        class = FileIdBothDirectoryInfo;
        let mut offset = 0;
        loop {
            let name_offset = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
            if offset + std::mem::size_of::<FILE_ID_BOTH_DIR_INFO>() > capacity
                || !offset.is_multiple_of(8)
            {
                return Err(invalid("invalid directory information"));
            }
            // SAFETY: the aligned header is wholly within the initialized buffer.
            let entry = unsafe {
                &*buffer
                    .as_ptr()
                    .cast::<u8>()
                    .add(offset)
                    .cast::<FILE_ID_BOTH_DIR_INFO>()
            };
            let length = entry.FileNameLength as usize;
            if !length.is_multiple_of(2) || offset + name_offset + length > capacity {
                return Err(invalid("invalid directory entry name"));
            }
            // SAFETY: the validated length is contained in the initialized,
            // aligned buffer; FileName is UTF-16.
            let name = OsString::from_wide(unsafe {
                std::slice::from_raw_parts(
                    buffer
                        .as_ptr()
                        .cast::<u8>()
                        .add(offset + name_offset)
                        .cast::<u16>(),
                    length / 2,
                )
            });
            if name != "." && name != ".." {
                let kind = if entry.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    EntryKind::Other
                } else if entry.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
                    EntryKind::Directory
                } else {
                    EntryKind::File
                };
                entries.push(DirectoryEntry { name, kind });
            }
            if entry.NextEntryOffset == 0 {
                break;
            }
            offset += entry.NextEntryOffset as usize;
        }
    }
}

pub(super) fn open_no_follow(path: &Path) -> io::Result<File> {
    validate_disk_path(path)?;
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(invalid("not a regular file"));
    }
    let file = OpenOptions::new()
        .read(true)
        .share_mode(SHARE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    verify(&file, Access::Read, true)?;
    Ok(file)
}
