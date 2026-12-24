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
    uid: u32,
}

impl LocalAddress for Address {
    fn new(build: &str) -> io::Result<Self> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        Self::with_directories(build, runtime.as_deref(), &std::env::temp_dir())
    }

    fn bind(&self) -> io::Result<Listener> {
        let directory = self.directory()?;
        match DirBuilder::new().mode(0o700).create(directory) {
            Ok(()) => fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        self.validate_directory()?;
        Ok(Listener {
            socket: UnixListener::bind(&self.path)?,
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

    fn with_directories(build: &str, runtime: Option<&Path>, temp: &Path) -> io::Result<Self> {
        let uid = geteuid().as_raw();
        let fallback = format!("vlie-{uid}");
        let candidates = runtime.into_iter().map(|parent| (parent, "vlie")).chain([
            (temp, fallback.as_str()),
            (Path::new("/tmp"), fallback.as_str()),
        ]);
        for (parent, directory) in candidates {
            if !parent.is_absolute() {
                continue;
            }
            let parent = match parent.canonicalize() {
                Ok(parent) => parent,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let path = parent.join(directory).join(format!("vlied-{build}.sock"));
            // Reserve the trailing NUL in sockaddr_un::sun_path on both systems.
            let capacity = if cfg!(target_os = "macos") { 104 } else { 108 };
            if path.as_os_str().len() < capacity {
                validate_ancestors(&parent, uid)?;
                return Ok(Self { path, uid });
            }
        }
        Err(io::Error::new(
            ErrorKind::InvalidInput,
            "no short IPC runtime path",
        ))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    fn directory(&self) -> io::Result<&Path> {
        self.path
            .parent()
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "missing IPC directory"))
    }

    fn validate_directory(&self) -> io::Result<()> {
        let metadata = fs::symlink_metadata(self.directory()?)?;
        if metadata.is_dir() && metadata.uid() == self.uid && metadata.mode() & 0o7777 == 0o700 {
            return Ok(());
        }
        Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "IPC directory must be user-owned with mode 0700",
        ))
    }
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

pub(crate) struct Listener {
    socket: UnixListener,
    uid: u32,
}

impl LocalListener for Listener {
    async fn accept(&self) -> Result<Stream, Error> {
        let (stream, _) = self.socket.accept().await?;
        verify_uid(&stream, self.uid).map_err(Error::Peer)?;
        Ok(stream)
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
        let address = Address::with_directories("reject", None, temp.path()).unwrap();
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
        let address =
            Address::with_directories("private", Some(temp.path()), Path::new("/tmp")).unwrap();
        let directory = address.directory().unwrap();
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
        let error = Address::with_directories("reject", Some(&runtime), temp.path()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn full_backlog_is_live_and_connect_retries() {
        let temp = runtime_parent();
        let address = Address::with_directories("backlog", None, temp.path()).unwrap();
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
    fn oversized_runtime_paths_fall_back_to_short_socket_path() {
        let temp = runtime_parent();
        let long = temp.path().join("a".repeat(110));
        fs::create_dir(&long).unwrap();
        let address = Address::with_directories("short", Some(&long), &long).unwrap();
        assert_eq!(
            address.path(),
            Path::new("/tmp")
                .canonicalize()
                .unwrap()
                .join(format!("vlie-{}", geteuid().as_raw()))
                .join("vlied-short.sock")
        );
    }
}
