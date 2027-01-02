// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::fs;
    use std::io;
    use vlie_extension_wasm::cache::*;

    #[test]
    fn write_atomic_refuses_payload_over_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("entry.cwasm");
        let oversized = vec![0; 64 * 1024 * 1024 - HEADER_LEN + 1];
        let err = write_atomic(dir.path(), &path, &[0u8; 32], &oversized).unwrap_err();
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
        let (_, metadata) = open_no_follow(&fifo).unwrap();
        assert!(!metadata.is_file());
        // `read_private_regular_file` refuses the FIFO and returns `None`.
        assert!(read_private_regular_file(dir.path(), &fifo).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn opened_windows_reparse_point_is_refused() {
        use std::process::Command;

        let dir = tempfile::tempdir().unwrap();
        let regular = dir.path().join("entry.cwasm");
        fs::write(&regular, b"regular").unwrap();
        let (_, metadata) = open_no_follow(&regular).unwrap();
        assert!(metadata.is_file());
        assert_eq!(read_private_regular_file(dir.path(), &regular), Some(b"regular".to_vec()));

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
        // The adapter refuses the opened junction on its metadata instead
        // of following it to the target directory.
        let error = open_no_follow(&junction).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(error.to_string(), "WebAssembly cache entry is a reparse point");
        assert!(read_private_regular_file(dir.path(), &junction).is_none());
    }
}

#[test]
fn cache_digest_binds_content_version_and_configuration_in_order() {
    use std::array;
    use std::path::PathBuf;
    use vlie_extension_wasm::cache::{DiskCache, compute_entry_digest};

    let content = array::from_fn(|i| u8::try_from(i).unwrap());
    let config = array::from_fn(|i| u8::try_from(i + 32).unwrap());
    let digest = compute_entry_digest(&content, "1.2", &config);
    let cache_dir = PathBuf::from("private-cache");
    let path = DiskCache::new(cache_dir.clone()).entry_path_for_digest(&digest);
    assert_eq!(path, cache_dir.join("90528cb06928c5de10dcb6727510aaeb023b6e308fe92b813f99a07880516cc3.cwasm"));
    assert_ne!(compute_entry_digest(&config, "1.2", &content), digest);
    for i in 0..32 {
        let mut changed_content = content;
        changed_content[i] ^= 1;
        assert_ne!(compute_entry_digest(&changed_content, "1.2", &config), digest);
        let mut changed_config = config;
        changed_config[i] ^= 1;
        assert_ne!(compute_entry_digest(&content, "1.2", &changed_config), digest);
    }
    for version in ["1.3", "1.20", "", "1.2\0", "11.2"] {
        assert_ne!(compute_entry_digest(&content, version, &config), digest);
    }
}

#[test]
fn cache_write_round_trips_exact_envelope_and_replaces_entry() {
    use sha2::{Digest, Sha256};
    use vlie_extension_wasm::cache::{read_private_regular_file, write_atomic};

    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let entry = cache.join("pack.cwasm");
    let key = [0x73; 32];
    let named_payloads = [b"first".as_slice(), b"second payload", b""]
        .into_iter()
        .map(<[u8]>::to_vec);
    // Include arbitrary non-UTF-8 byte values across the length-byte and
    // SHA-256 compression-block boundaries.
    let generated = [1, 63, 64, 65, 255, 256, 257, 1024].into_iter().map(|size| {
        (0..size).map(|i| u8::try_from((i * 73 + 19) % 256).unwrap()).collect::<Vec<_>>()
    });
    for payload in named_payloads.chain(generated) {
        write_atomic(&cache, &entry, &key, &payload).unwrap();
        let bytes = read_private_regular_file(&cache, &entry).unwrap();
        let mut expected = b"VLIECW01".to_vec();
        expected.extend(key);
        expected.extend(Sha256::digest(&payload));
        expected.extend(u64::try_from(payload.len()).unwrap().to_le_bytes());
        expected.extend(payload);
        assert_eq!(bytes, expected);
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 1);
    }
}

#[test]
fn cache_atomic_failure_does_not_replace_a_directory_or_leak_temporary_file() {
    use vlie_extension_wasm::cache::write_atomic;

    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let target = cache.join("pack.cwasm");
    std::fs::create_dir_all(&target).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let marker = target.join("marker");
    std::fs::write(&marker, "keep").unwrap();
    assert!(write_atomic(&cache, &target, &[0; 32], b"payload").is_err());
    assert_eq!(std::fs::read_to_string(marker).unwrap(), "keep");
    assert_eq!(std::fs::read_dir(cache).unwrap().count(), 1);
}

#[test]
fn cache_reader_refuses_nonregular_missing_and_oversized_entries() {
    use vlie_extension_wasm::cache::read_private_regular_file;

    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let entry = cache.join("pack.cwasm");
    assert!(read_private_regular_file(&cache, &entry).is_none());
    std::fs::create_dir_all(&entry).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    assert!(read_private_regular_file(&cache, &entry).is_none());
    std::fs::remove_dir(&entry).unwrap();
    assert!(read_private_regular_file(&cache, &entry).is_none());
    std::fs::write(&entry, b"small").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&entry, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert_eq!(read_private_regular_file(&cache, &entry), Some(b"small".to_vec()));
    std::fs::OpenOptions::new().write(true).open(&entry).unwrap().set_len(64 * 1024 * 1024 + 1).unwrap();
    assert!(read_private_regular_file(&cache, &entry).is_none());
}

#[cfg(unix)]
#[test]
fn cache_reader_and_writer_refuse_a_symlinked_cache_root() {
    use std::os::unix::fs::symlink;
    use vlie_extension_wasm::cache::{read_private_regular_file, write_atomic};

    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    let linked = dir.path().join("linked");
    let entry = real.join("pack.cwasm");
    write_atomic(&real, &entry, &[0; 32], b"old").unwrap();
    let original = std::fs::read(&entry).unwrap();
    symlink(&real, &linked).unwrap();
    assert!(read_private_regular_file(&linked, &linked.join("pack.cwasm")).is_none());
    let error = write_atomic(&linked, &linked.join("pack.cwasm"), &[0; 32], b"new").unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(std::fs::read(entry).unwrap(), original);
}
