// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::{io, path::Path};
    #[cfg(any(unix, windows))]
    use std::fs;
    use vlie_extension_wasm::cache::*;

    #[test]
    fn write_atomic_refuses_payload_over_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("entry.cwasm");
        let err = write_atomic_within(dir.path(), &path, &[0u8; 32], &[1u8; 32], HEADER_LEN + 16)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn fifo_cache_entry_does_not_block_and_is_ignored() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let fifo = dir.path().join("pipe.cwasm");
        let c_path = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: `c_path` is a valid NUL-terminated path created in this temp dir.
        let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
        assert_eq!(rc, 0, "mkfifo failed: {}", io::Error::last_os_error());

        // `open_no_follow` uses `O_NONBLOCK`, so opening a writerless FIFO
        // returns immediately instead of hanging.
        let opened = open_no_follow(&fifo).unwrap();
        assert!(!opened.metadata().unwrap().is_file());
        // `read_private_regular_file` refuses the FIFO and returns `None`.
        assert!(read_private_regular_file(dir.path(), &fifo).is_none());
    }

    #[test]
    fn windows_reparse_point_attribute_check_refuses_reparse_flag() {
        let path = Path::new("entry.cwasm");
        assert!(!check_opened_windows_reparse(
            path,
            WINDOWS_FILE_ATTRIBUTE_REPARSE_POINT
        ));
        assert!(!check_opened_windows_reparse(
            path,
            WINDOWS_FILE_ATTRIBUTE_REPARSE_POINT | 0x0020
        ));
        assert!(check_opened_windows_reparse(path, 0x0020));
        assert!(check_opened_windows_reparse(path, 0));
    }

    #[cfg(windows)]
    #[test]
    fn opened_windows_reparse_point_is_refused() {
        use std::os::windows::fs::MetadataExt;
        use std::process::Command;

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target_dir");
        fs::create_dir(&target).unwrap();
        let junction = dir.path().join("junction_entry");
        // Directory junctions (`mklink /J`) require no symlink privileges on Windows.
        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(&target)
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J must succeed");
        let opened = open_no_follow(&junction).unwrap();
        let attrs = opened.metadata().unwrap().file_attributes();
        assert!(!check_opened_windows_reparse(&junction, attrs));
    }
}
