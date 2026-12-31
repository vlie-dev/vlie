// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, DirBuilder};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use rustix::fs::{FlockOperation, Mode, OFlags};
use rustix::process::geteuid;
use tokio::net::{UnixListener, UnixStream};

use super::{CONNECT_RETRY_DELAY, LocalAddress, LocalListener};
use crate::{EndpointState, Error};

pub(crate) type Stream = UnixStream;

#[derive(Debug)]
pub(crate) struct Address {
    path: PathBuf,
    run_dir: PathBuf,
    uid: u32,
}

impl LocalAddress for Address {
    type Stream = UnixStream;

    fn new(name: &str) -> io::Result<Self> {
        let uid = geteuid().as_raw();
        let (parent, directory) = platform_directory(uid);
        Self::in_run_dir(name, &parent, &directory, uid)
    }

    fn in_directory(name: &str, parent: &Path) -> io::Result<Self> {
        Self::in_run_dir(name, parent, "vlie", geteuid().as_raw())
    }

    fn run_dir(&self) -> &Path {
        &self.run_dir
    }

    fn create_run_dir(&self) -> io::Result<()> {
        match DirBuilder::new().mode(0o700).create(&self.run_dir) {
            Ok(()) => fs::set_permissions(&self.run_dir, fs::Permissions::from_mode(0o700))?,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        self.validate_directory()
    }

    fn file(&self, extension: &str) -> PathBuf {
        self.path.with_extension(extension)
    }

    fn bind(&self) -> io::Result<Listener> {
        self.create_run_dir()?;
        let socket = UnixListener::bind(&self.path)?;
        Ok(Listener {
            socket,
            identity: identity(&self.path)?,
            path: self.path.clone(),
            uid: self.uid,
            _named_lock: None,
        })
    }

    async fn connect(&self) -> Result<Stream, Error> {
        self.validate_directory()?;
        connect_with_uid(&self.path, self.uid).await
    }

    async fn probe(&self) -> io::Result<EndpointState> {
        match self.open_once().await {
            Ok(stream) => {
                verify_uid(&stream, self.uid)?;
                Ok(EndpointState::Live)
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(EndpointState::Live),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(EndpointState::Absent),
            Err(error) if error.kind() == ErrorKind::ConnectionRefused => {
                match fs::symlink_metadata(&self.path) {
                    Ok(metadata)
                        if metadata.file_type().is_socket() && metadata.uid() == self.uid =>
                    {
                        Ok(EndpointState::Stale)
                    }
                    Err(error) if error.kind() == ErrorKind::NotFound => Ok(EndpointState::Absent),
                    Err(error) => Err(error),
                    Ok(_) => Err(io::Error::new(
                        ErrorKind::InvalidData,
                        "unexpected IPC endpoint file",
                    )),
                }
            }
            Err(error) => Err(error),
        }
    }
}

impl Address {
    async fn open_once(&self) -> io::Result<Stream> {
        self.validate_directory()?;
        UnixStream::connect(&self.path).await
    }

    /// The address whose run directory is `directory` in `parent`.
    fn in_run_dir(build: &str, parent: &Path, directory: &str, uid: u32) -> io::Result<Self> {
        let parent = parent.canonicalize()?;
        let run_dir = parent.join(directory);
        let path = run_dir.join(format!("vlied-{build}.sock"));
        check_length(&path)?;
        validate_ancestors(&parent, uid)?;
        Ok(Self { path, run_dir, uid })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    fn validate_directory(&self) -> io::Result<()> {
        let metadata = fs::symlink_metadata(&self.run_dir)?;
        if metadata.is_dir() && metadata.uid() == self.uid && metadata.mode() & 0o7777 == 0o700 {
            return Ok(());
        }
        Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "IPC directory must be user-owned with mode 0700",
        ))
    }
}

/// Whether a socket path leaves room for the trailing NUL in `sockaddr_un::sun_path`.
fn check_length(path: &Path) -> io::Result<()> {
    let capacity = if cfg!(target_os = "macos") { 104 } else { 108 };
    if path.as_os_str().len() < capacity {
        return Ok(());
    }
    Err(io::Error::new(
        ErrorKind::InvalidInput,
        format!("{} is too long for a socket", path.display()),
    ))
}

/// Listen on a socket a user named, for the same user only. A socket of this user that no
/// process listens on is replaced; any other file is left alone.
pub(crate) async fn listen_at_path(path: &Path) -> io::Result<Listener> {
    let uid = geteuid().as_raw();
    let parent = path
        .parent()
        .filter(|_| crate::address::valid_unix_path(path));
    let (Some(parent), Some(name)) = (parent, path.file_name()) else {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "expected an absolute socket path",
        ));
    };
    let parent = parent.canonicalize()?;
    let path = parent.join(name);
    check_length(&path)?;
    validate_ancestors(&parent, uid)?;
    // Different engine builds have distinct startup locks. Coordinate an
    // explicitly named socket by its path, including stale-file replacement.
    let lock = lock_named_socket(&path, uid)?;
    if let Err(error) = UnixStream::connect(&path).await
        && error.kind() == ErrorKind::ConnectionRefused
        && fs::symlink_metadata(&path)
            .is_ok_and(|found| found.file_type().is_socket() && found.uid() == uid)
    {
        fs::remove_file(&path)?;
    }
    let socket = UnixListener::bind(&path)?;
    // The peer check admits this user alone; the mode says so to everyone else.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    Ok(Listener {
        socket,
        identity: identity(&path)?,
        path,
        uid,
        _named_lock: Some(lock),
    })
}

/// Keep a user-owned lock beside the socket. Its file remains after shutdown so
/// contenders always lock the same inode, including after a crash.
fn lock_named_socket(path: &Path, uid: u32) -> io::Result<fs::File> {
    let mut name = path.as_os_str().to_os_string();
    name.push(".vlied.lock");
    let file = fs::File::from(rustix::fs::open(
        Path::new(&name),
        OFlags::CREATE | OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::RUSR | Mode::WUSR,
    )?);
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "IPC address lock must be a private user-owned file",
        ));
    }
    rustix::fs::flock(&file, FlockOperation::NonBlockingLockExclusive).map_err(|error| {
        if error == rustix::io::Errno::WOULDBLOCK {
            io::Error::new(
                ErrorKind::AddrInUse,
                "another daemon owns the socket address",
            )
        } else {
            error.into()
        }
    })?;
    Ok(file)
}

/// Connect to a socket a user named, and check that this user serves it.
pub(crate) async fn connect_to_path(path: &Path) -> Result<UnixStream, Error> {
    check_length(path)?;
    connect_with_uid(path, geteuid().as_raw()).await
}

/// Both socket address forms retry a full listen queue within the caller's
/// connection deadline and verify the peer before handing over the stream.
async fn connect_with_uid(path: &Path, uid: u32) -> Result<UnixStream, Error> {
    let stream = loop {
        match UnixStream::connect(path).await {
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                tokio::time::sleep(CONNECT_RETRY_DELAY).await;
            }
            result => break result?,
        }
    };
    verify_uid(&stream, uid).map_err(Error::Peer)?;
    Ok(stream)
}

pub(crate) fn listen_at_pipe(_pipe: &str) -> io::Result<Listener> {
    Err(super::foreign("npipe://"))
}

pub(crate) async fn connect_to_pipe(_pipe: &str) -> Result<UnixStream, Error> {
    Err(super::foreign("npipe://").into())
}

/// Where the user's run directory is, and its name there. Environment variables such as
/// `XDG_RUNTIME_DIR` and `TMPDIR` play no part, because a service, a remote shell and a terminal
/// of one user often differ in them and must still find one daemon.
fn platform_directory(uid: u32) -> (PathBuf, String) {
    // What `XDG_RUNTIME_DIR` names in a login session, where the system keeps one.
    #[cfg(target_os = "linux")]
    {
        let login = PathBuf::from(format!("/run/user/{uid}"));
        if fs::symlink_metadata(&login).is_ok_and(|found| found.is_dir() && found.uid() == uid) {
            return (login, "vlie".to_owned());
        }
    }
    (PathBuf::from("/tmp"), format!("vlie-{uid}"))
}

fn validate_ancestors(parent: &Path, uid: u32) -> io::Result<()> {
    for directory in parent.ancestors() {
        let metadata = fs::symlink_metadata(directory)?;
        let trusted_owner = metadata.uid() == 0 || metadata.uid() == uid;
        let mode = metadata.mode();
        // A sticky directory such as /tmp protects entries owned by trusted users.
        if !metadata.is_dir() || !trusted_owner || (mode & 0o022 != 0 && mode & 0o1000 == 0) {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "untrusted IPC runtime ancestor",
            ));
        }
    }
    Ok(())
}

/// The device and inode of the socket at `path`.
fn identity(path: &Path) -> io::Result<(u64, u64)> {
    let metadata = fs::symlink_metadata(path)?;
    Ok((metadata.dev(), metadata.ino()))
}

pub(crate) struct Listener {
    socket: UnixListener,
    path: PathBuf,
    /// Which file the listener created at `path`.
    identity: (u64, u64),
    uid: u32,
    /// A named listener holds the path lock until its socket is closed.
    _named_lock: Option<fs::File>,
}

impl LocalListener for Listener {
    type Stream = UnixStream;

    async fn accept(&self) -> Result<Stream, Error> {
        let (stream, _) = self.socket.accept().await?;
        verify_uid(&stream, self.uid).map_err(Error::Peer)?;
        Ok(stream)
    }

    fn close(self) -> io::Result<()> {
        // The path goes first, so a client finds either this listener or none.
        match identity(&self.path) {
            Ok(found) if found == self.identity => fs::remove_file(&self.path),
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

fn verify_uid(stream: &UnixStream, expected: u32) -> io::Result<()> {
    if stream.peer_cred()?.uid() == expected {
        return Ok(());
    }
    Err(io::Error::new(
        ErrorKind::PermissionDenied,
        "IPC peer UID differs",
    ))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{OpenOptionsExt as _, symlink};
    use tempfile::{Builder, TempDir};
    use tokio::io::AsyncReadExt;

    use super::*;

    fn runtime_parent() -> TempDir {
        Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .unwrap()
    }

    #[tokio::test]
    async fn rejected_peer_gets_no_answer() {
        let temp = runtime_parent();
        let address = Address::in_directory("reject", temp.path()).unwrap();
        let mut listener = address.bind().unwrap();
        listener.uid ^= 1;
        let mut client = UnixStream::connect(address.path()).await.unwrap();
        assert!(matches!(
            listener.accept().await.unwrap_err(),
            Error::Peer(error) if error.kind() == ErrorKind::PermissionDenied
        ));
        assert_eq!(client.read(&mut [0]).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn runtime_directory_rejects_broad_permissions_and_symlinks() {
        let temp = runtime_parent();
        #[cfg(target_os = "linux")]
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o2700)).unwrap();
        let address = Address::in_directory("private", temp.path()).unwrap();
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
        let error = Address::in_directory("reject", &runtime).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn full_backlog_is_live_and_connect_retries() {
        let temp = runtime_parent();
        let address = Address::in_directory("backlog", temp.path()).unwrap();
        let listener = address.bind().unwrap();
        // On Linux a backlog of zero leaves one pending connection slot.
        rustix::net::listen(&listener.socket, 0).unwrap();
        let queued = UnixStream::connect(address.path()).await.unwrap();
        let error = UnixStream::connect(address.path()).await.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        assert_eq!(address.probe().await.unwrap(), EndpointState::Live);

        let mut waiting = std::pin::pin!(address.connect());
        assert!(futures_util::poll!(waiting.as_mut()).is_pending());
        let _first = listener.accept().await.unwrap();
        let _second = tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
            .await
            .unwrap()
            .unwrap();
        drop(queued);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn addressed_socket_retries_a_full_backlog() {
        let temp = runtime_parent();
        let path = temp.path().join("addressed.sock");
        let listener = listen_at_path(&path).await.unwrap();
        rustix::net::listen(&listener.socket, 0).unwrap();
        let queued = UnixStream::connect(&path).await.unwrap();
        let mut waiting = std::pin::pin!(connect_to_path(&path));
        assert!(futures_util::poll!(waiting.as_mut()).is_pending());
        let _first = listener.accept().await.unwrap();
        let _second = tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
            .await
            .unwrap()
            .unwrap();
        drop(queued);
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
        let error = listen_at_path(&path).await.err().unwrap();
        assert_eq!(error.kind(), ErrorKind::AddrInUse);
        assert_eq!(identity(&path).unwrap(), stale_identity);
        drop(lock);
        let listener = listen_at_path(&path).await.unwrap();
        let alias = temp.path().join("alias");
        symlink(temp.path(), &alias).unwrap();
        let error = listen_at_path(&alias.join("addressed.sock"))
            .await
            .err()
            .unwrap();
        assert_eq!(error.kind(), ErrorKind::AddrInUse);
        assert!(listen_at_path(&path).await.is_err());
        drop(listener);
        let replacement = listen_at_path(&path).await.unwrap();
        replacement.close().unwrap();
        assert!(!path.exists());
        assert!(lock_path.is_file());
    }

    #[tokio::test]
    async fn named_socket_refuses_unsafe_lock_files_and_ancestors() {
        let temp = runtime_parent();
        let path = temp.path().join("addressed.sock");
        let lock_path = temp.path().join("addressed.sock.vlied.lock");
        let other = temp.path().join("other");
        fs::write(&other, "unchanged").unwrap();
        symlink(&other, &lock_path).unwrap();
        assert!(listen_at_path(&path).await.is_err());
        assert_eq!(fs::read_to_string(&other).unwrap(), "unchanged");
        assert!(!path.exists());
        fs::remove_file(&lock_path).unwrap();
        fs::write(&lock_path, "unchanged").unwrap();
        for mode in [0o666, 0o640, 0o604, 0o610] {
            fs::set_permissions(&lock_path, fs::Permissions::from_mode(mode)).unwrap();
            let error = listen_at_path(&path)
                .await
                .err()
                .expect("lock must be private");
            assert_eq!(error.kind(), ErrorKind::PermissionDenied, "mode {mode:o}");
            assert_eq!(fs::read_to_string(&lock_path).unwrap(), "unchanged");
            assert!(!path.exists());
        }
        fs::remove_file(&lock_path).unwrap();
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o777)).unwrap();
        assert!(listen_at_path(&path).await.is_err());
        assert!(!path.exists());
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700)).unwrap();
        assert!(listen_at_path(&path.join(".")).await.is_err());
        assert!(!path.exists());
    }

    #[test]
    fn a_directory_too_long_for_a_socket_is_refused() {
        let temp = runtime_parent();
        let long = temp.path().join("a".repeat(110));
        fs::create_dir(&long).unwrap();
        let error = Address::in_directory("short", &long).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
}
