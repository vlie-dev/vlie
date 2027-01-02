// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt as _, PermissionsExt, symlink};
use std::path::Path;
use tokio::net::UnixListener;
use vlie_ipc::{Address, Endpoint, EndpointState, Error, Listener, connect_at};

use super::directories::{private_directory, socket_of};

fn identity(path: &Path) -> io::Result<(u64, u64)> {
    let metadata = fs::symlink_metadata(path)?;
    Ok((metadata.dev(), metadata.ino()))
}

#[tokio::test]
async fn runtime_directory_rejects_broad_permissions_and_symlinks() {
    let temp = private_directory();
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

/// A probe and a start hold the directory to the same rule.
#[tokio::test]
async fn only_a_private_directory_of_the_user_is_used() {
    let temp = private_directory();
    let endpoint = Endpoint::in_directory("modes", temp.path()).unwrap();
    let directory = endpoint.run_dir();
    fs::create_dir(directory).unwrap();
    for (mode, allowed) in [
        (0o700, true),
        (0o701, false),
        (0o710, false),
        (0o740, false),
        (0o770, false),
        (0o500, false),
        (0o1700, false),
    ] {
        fs::set_permissions(directory, fs::Permissions::from_mode(mode)).unwrap();
        let probed = endpoint.probe().await.map_err(|error| error.kind());
        let created = endpoint.create_run_dir().map_err(|error| error.kind());
        let connected = endpoint.connect().await.err().unwrap();
        if allowed {
            assert_eq!(probed, Ok(EndpointState::Absent), "{mode:o}");
            assert_eq!(created, Ok(()), "{mode:o}");
            assert!(connected.is_unserved(), "{mode:o}: {connected}");
        } else {
            assert_eq!(probed, Err(ErrorKind::PermissionDenied), "{mode:o}");
            assert_eq!(created, Err(ErrorKind::PermissionDenied), "{mode:o}");
            assert!(
                matches!(&connected, Error::Io(e) if e.kind() == ErrorKind::PermissionDenied),
                "{mode:o}: {connected}"
            );
            assert!(endpoint.bind().is_err(), "{mode:o}");
        }
        // What is there keeps its mode, so a directory another user opened is never repaired.
        assert_eq!(fs::metadata(directory).unwrap().mode() & 0o7777, mode);
    }
    fs::remove_dir(directory).unwrap();
    fs::write(directory, "").unwrap();
    fs::set_permissions(directory, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        endpoint.create_run_dir().unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
}

#[test]
fn the_run_directory_is_made_once_and_only_in_its_parent() {
    let temp = private_directory();
    let endpoint = Endpoint::in_directory("made", temp.path()).unwrap();
    assert!(!endpoint.run_dir().exists(), "naming it makes nothing");
    endpoint.create_run_dir().unwrap();
    endpoint.create_run_dir().unwrap();
    assert_eq!(
        fs::metadata(endpoint.run_dir()).unwrap().mode() & 0o7777,
        0o700
    );

    let parent = temp.path().join("gone");
    fs::create_dir(&parent).unwrap();
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o700)).unwrap();
    let endpoint = Endpoint::in_directory("gone", &parent).unwrap();
    fs::remove_dir(&parent).unwrap();
    assert_eq!(
        endpoint.create_run_dir().unwrap_err().kind(),
        ErrorKind::NotFound
    );
}

/// REQ-0770: whoever can write to a directory above the sockets can put others in their place.
#[tokio::test]
async fn runtime_directory_rejects_an_untrusted_ancestor() {
    let temp = private_directory();
    let above = temp.path().join("above");
    let runtime = above.join("run");
    fs::create_dir_all(&runtime).unwrap();
    fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).unwrap();
    for (mode, trusted) in [
        (0o700, true),
        (0o755, true),
        (0o775, false),
        (0o757, false),
        (0o777, false),
        // The sticky bit keeps others from replacing what the user owns.
        (0o1777, true),
    ] {
        fs::set_permissions(&above, fs::Permissions::from_mode(mode)).unwrap();
        let endpoint = Endpoint::in_directory("ancestor", &runtime).map(drop);
        let named = Listener::bind_at(&Address::Unix(runtime.join("named.sock")), None).await;
        let named = named.and_then(Listener::close);
        for outcome in [endpoint, named] {
            assert_eq!(
                outcome.map_err(|error| error.kind()),
                if trusted {
                    Ok(())
                } else {
                    Err(ErrorKind::PermissionDenied)
                },
                "{mode:o}"
            );
        }
    }
    let file = temp.path().join("file");
    fs::write(&file, "").unwrap();
    assert_eq!(
        Endpoint::in_directory("file", &file).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
}

#[tokio::test]
async fn addressed_socket_replacement_is_serialized_by_path() {
    let temp = private_directory();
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

#[tokio::test]
async fn named_socket_refuses_unsafe_lock_files_and_ancestors() {
    let temp = private_directory();
    let path = temp.path().join("addressed.sock");
    let lock_path = temp.path().join("addressed.sock.vlied.lock");
    let other = temp.path().join("other");
    fs::write(&other, "unchanged").unwrap();
    // The file itself would do for a lock, so only the link can be what is refused.
    fs::set_permissions(&other, fs::Permissions::from_mode(0o600)).unwrap();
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

/// The address of a socket holds 104 bytes on macOS and 108 on Linux, the NUL at its end included.
const LONGEST: usize = if cfg!(target_os = "macos") { 103 } else { 107 };

/// A directory in `parent` whose path has `length` bytes.
fn directory_of_length(parent: &Path, length: usize) -> std::path::PathBuf {
    let parent = parent.canonicalize().unwrap();
    let directory = parent.join("a".repeat(length - parent.as_os_str().len() - 1));
    fs::create_dir(&directory).unwrap();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(directory.as_os_str().len(), length);
    directory
}

#[tokio::test]
async fn a_directory_too_long_for_a_socket_is_refused() {
    let temp = private_directory();
    let name = format!("/vlie/vlied-{}.sock", "0".repeat(32));
    let longest = directory_of_length(temp.path(), LONGEST - name.len());
    let endpoint = Endpoint::in_directory("long", &longest).unwrap();
    assert_eq!(socket_of(&endpoint).as_os_str().len(), LONGEST);
    let listener = endpoint.bind().unwrap();
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Live);
    listener.close().unwrap();

    let longer = directory_of_length(temp.path(), LONGEST - name.len() + 1);
    let error = Endpoint::in_directory("long", &longer).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
}

#[tokio::test]
async fn a_named_socket_too_long_to_bind_is_refused_on_both_sides() {
    let temp = private_directory();
    let parent = temp.path().canonicalize().unwrap();
    let path = |length: usize| parent.join("s".repeat(length - parent.as_os_str().len() - 1));
    let address = Address::Unix(path(LONGEST));
    let listener = Listener::bind_at(&address, None).await.unwrap();
    let (admitted, client) = tokio::join!(
        async { listener.accept().await.unwrap().handshake().await },
        connect_at(&address, "build", None),
    );
    admitted.unwrap();
    client.unwrap();

    let address = Address::Unix(path(LONGEST + 1));
    let error = Listener::bind_at(&address, None).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert!(error.to_string().contains("too long"), "{error}");
    let error = connect_at(&address, "build", None).await.err().unwrap();
    assert!(error.to_string().contains("too long"), "{error}");
}

/// `SPC-0755` names the places: what the system keeps for a login, else a directory of the user's
/// own in `/tmp`.
#[test]
fn the_platforms_directory_is_the_users_own() {
    let uid = rustix::process::geteuid().as_raw();
    let login = Path::new("/run/user").join(uid.to_string());
    let kept = cfg!(target_os = "linux")
        && fs::symlink_metadata(&login).is_ok_and(|found| found.is_dir() && found.uid() == uid);
    let expected = if kept {
        login.join("vlie")
    } else {
        let temporary = Path::new("/tmp").canonicalize().unwrap();
        temporary.join(format!("vlie-{uid}"))
    };
    let endpoint = Endpoint::for_build("platform").unwrap();
    assert_eq!(endpoint.run_dir(), expected);
}
