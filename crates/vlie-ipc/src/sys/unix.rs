// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, DirBuilder};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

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
        })
    }

    async fn connect(&self) -> Result<Stream, Error> {
        self.validate_directory()?;
        let stream = loop {
            match UnixStream::connect(&self.path).await {
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    tokio::time::sleep(CONNECT_RETRY_DELAY).await;
                }
                result => break result?,
            }
        };
        verify_uid(&stream, self.uid).map_err(Error::Peer)?;
        Ok(stream)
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
        // Reserve the trailing NUL in sockaddr_un::sun_path on both systems.
        let capacity = if cfg!(target_os = "macos") { 104 } else { 108 };
        if path.as_os_str().len() >= capacity {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                format!("{} is too long for a socket", path.display()),
            ));
        }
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
}

impl LocalListener for Listener {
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
    use std::os::unix::fs::symlink;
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

    #[test]
    fn a_directory_too_long_for_a_socket_is_refused() {
        let temp = runtime_parent();
        let long = temp.path().join("a".repeat(110));
        fs::create_dir(&long).unwrap();
        let error = Address::in_directory("short", &long).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
}
