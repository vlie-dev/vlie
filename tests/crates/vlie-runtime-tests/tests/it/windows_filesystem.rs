// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#![cfg(windows)]

use std::fs::File;
use std::path::Path;
use vlie_runtime::filesystem::open_read;

#[cfg(windows)]
#[test]
fn authorized_handles_reject_windows_named_pipe_and_device() {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_WAIT};

    let name = format!(r"\\.\pipe\vlie-filesystem-test-{}", std::process::id());
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: the name is NUL-terminated and the optional security
    // attributes pointer is null. The returned handle is owned below.
    let handle = unsafe {
        CreateNamedPipeW(
            wide.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_WAIT,
            1,
            4096,
            4096,
            0,
            std::ptr::null(),
        )
    };
    assert_ne!(handle, INVALID_HANDLE_VALUE);
    // SAFETY: CreateNamedPipeW succeeded and transferred ownership.
    let _server = unsafe { File::from_raw_handle(handle) };
    assert!(open_read(Path::new(&name)).is_err());
    assert!(open_read(Path::new("NUL")).is_err());
}
