// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt as _, PermissionsExt, symlink};
use std::path::Path;
use tempfile::{Builder, TempDir};
use tokio::net::UnixListener;
use vlie_ipc::{Address, Endpoint, Listener};

fn identity(path: &Path) -> io::Result<(u64, u64)> {
    let metadata = fs::symlink_metadata(path)?;
    Ok((metadata.dev(), metadata.ino()))
}

fn runtime_parent() -> TempDir {
    Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .unwrap()
}

#[tokio::test]
async fn runtime_directory_rejects_broad_permissions_and_symlinks() {
    let temp = runtime_parent();
    #[cfg(target_os = "linux")]
    fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o2700)).unwrap();
    let address = Endpoint::in_directory("private", temp.path()).unwrap();
    let directory = address.run_dir();
    assert_eq!(directory.file_name().unwrap(), "vlie");
    let listener = address.bind().unwrap();
    assert_eq!(fs::metadata(directory).unwrap().mode() & 0o7777, 0o700);
    drop(listener);
    fs::set_permissions(directory, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        address.probe().await.unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    fs::remove_dir_all(directory).unwrap();
    symlink(temp.path(), directory).unwrap();
    assert_eq!(
        address.probe().await.unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
}

#[test]
fn runtime_directory_rejects_an_untrusted_ancestor() {
    let temp = runtime_parent();
    let writable = temp.path().join("writable");
    let runtime = writable.join("run");
    fs::create_dir_all(&runtime).unwrap();
    fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&writable, fs::Permissions::from_mode(0o777)).unwrap();
    let error = Endpoint::in_directory("reject", &runtime).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
}

#[tokio::test]
async fn addressed_socket_replacement_is_serialized_by_path() {
    let temp = runtime_parent();
    let path = temp.path().join("addressed.sock");
    drop(UnixListener::bind(&path).unwrap());
    let stale_identity = identity(&path).unwrap();
    let lock_path = temp.path().join("addressed.sock.vlied.lock");
    let lock = fs::OpenOptions::new()
        .mode(0o600)
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .unwrap();
    lock.try_lock().unwrap();
    // Another process is between its observation of a stale socket and
    // publishing the replacement. No contender may alter that path.
    let error = Listener::bind_at(&Address::Unix(path.clone()), None)
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::AddrInUse);
    assert_eq!(identity(&path).unwrap(), stale_identity);
    // The test stands in for another listener releasing its address lock.
    // Unlock explicitly even if a concurrent fork inherited this descriptor.
    lock.unlock().unwrap();
    drop(lock);
    let listener = Listener::bind_at(&Address::Unix(path.clone()), None)
        .await
        .unwrap();
    let alias = temp.path().join("alias");
    symlink(temp.path(), &alias).unwrap();
    let error = Listener::bind_at(&Address::Unix(alias.join("addressed.sock")), None)
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::AddrInUse);
    assert!(
        Listener::bind_at(&Address::Unix(path.clone()), None)
            .await
            .is_err()
    );
    drop(listener);
    let replacement = Listener::bind_at(&Address::Unix(path.clone()), None)
        .await
        .unwrap();
    replacement.close().unwrap();
    assert!(!path.exists());
    assert!(lock_path.is_file());
}

/// A forked child temporarily shares the listener's open file description,
/// even when its descriptors will be closed by exec.
#[tokio::test]
async fn addressed_socket_lock_is_released_while_child_is_starting() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    use std::time::Duration;

    let temp = runtime_parent();
    let path = temp.path().join("addressed.sock");
    let address = Address::Unix(path.clone());
    let listener = Listener::bind_at(&address, None).await.unwrap();
    let (mut parent, child) = UnixStream::pair().unwrap();
    parent
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    child
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let starting = std::thread::spawn(move || {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", ":"]);
        // SAFETY: the child performs only async-signal-safe read and write
        // syscalls before exec, using the inherited synchronization socket.
        unsafe {
            command.pre_exec(move || {
                rustix::io::write(&child, &[1])?;
                rustix::io::read(&child, &mut [0])?;
                Ok(())
            });
        }
        command.status().unwrap()
    });
    parent.read_exact(&mut [0]).unwrap();
    drop(listener);
    // The inherited socket itself remains open until exec. Test the path
    // lock independently, so that socket lifetime cannot mask the lock leak.
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(temp.path().join("addressed.sock.vlied.lock"))
        .unwrap();
    let acquired = lock.try_lock();
    if acquired.is_ok() {
        lock.unlock().unwrap();
    }
    drop(lock);
    parent.write_all(&[1]).unwrap();
    assert!(starting.join().unwrap().success());
    assert!(
        acquired.is_ok(),
        "dropped listener still owns the path lock: {acquired:?}"
    );
    let replacement = Listener::bind_at(&address, None).await.unwrap();
    replacement.close().unwrap();
}

#[tokio::test]
async fn named_socket_refuses_unsafe_lock_files_and_ancestors() {
    let temp = runtime_parent();
    let path = temp.path().join("addressed.sock");
    let lock_path = temp.path().join("addressed.sock.vlied.lock");
    let other = temp.path().join("other");
    fs::write(&other, "unchanged").unwrap();
    symlink(&other, &lock_path).unwrap();
    assert!(
        Listener::bind_at(&Address::Unix(path.clone()), None)
            .await
            .is_err()
    );
    assert_eq!(fs::read_to_string(&other).unwrap(), "unchanged");
    assert!(!path.exists());
    fs::remove_file(&lock_path).unwrap();
    fs::write(&lock_path, "unchanged").unwrap();
    for mode in [0o666, 0o640, 0o604, 0o610] {
        fs::set_permissions(&lock_path, fs::Permissions::from_mode(mode)).unwrap();
        let error = Listener::bind_at(&Address::Unix(path.clone()), None)
            .await
            .err()
            .expect("lock must be private");
        assert_eq!(error.kind(), ErrorKind::PermissionDenied, "mode {mode:o}");
        assert_eq!(fs::read_to_string(&lock_path).unwrap(), "unchanged");
        assert!(!path.exists());
    }
    fs::remove_file(&lock_path).unwrap();
    fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o777)).unwrap();
    assert!(
        Listener::bind_at(&Address::Unix(path.clone()), None)
            .await
            .is_err()
    );
    assert!(!path.exists());
    fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        Listener::bind_at(&Address::Unix(path.join(".")), None)
            .await
            .is_err()
    );
    assert!(!path.exists());
}

#[test]
fn a_directory_too_long_for_a_socket_is_refused() {
    let temp = runtime_parent();
    let long = temp.path().join("a".repeat(110));
    fs::create_dir(&long).unwrap();
    let error = Endpoint::in_directory("short", &long).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
}
