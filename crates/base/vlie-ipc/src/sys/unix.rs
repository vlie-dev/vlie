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
use crate::{EndpointState, Error, wire};

pub type Stream = UnixStream;

#[derive(Debug)]
pub struct Address {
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
        let found = match self.open_once().await {
            Ok(stream) => admit(stream, self.uid).map(|_| EndpointState::Live),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(EndpointState::Live),
            Err(error) if error.kind() == ErrorKind::ConnectionRefused => self.refused(),
            Err(error) => Err(error),
        };
        match found {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(EndpointState::Absent),
            found => found,
        }
    }
}

impl Address {
    async fn open_once(&self) -> io::Result<Stream> {
        self.validate_directory()?;
        UnixStream::connect(&self.path).await
    }

    /// The state of an endpoint that refused a connection.
    fn refused(&self) -> io::Result<EndpointState> {
        let metadata = fs::symlink_metadata(&self.path)?;
        if metadata.file_type().is_socket() && metadata.uid() == self.uid {
            return Ok(EndpointState::Stale);
        }
        Err(io::Error::new(
            ErrorKind::InvalidData,
            "unexpected IPC endpoint file",
        ))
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

    pub fn path(&self) -> &Path {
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

/// Listen on a socket a user named with a valid address, for the same user only. A socket of this
/// user that no process listens on is replaced; any other file is left alone.
pub async fn listen_at_path(path: &Path) -> io::Result<Listener> {
    let uid = geteuid().as_raw();
    // A valid address has both a directory and a name.
    let parent = path.parent().unwrap_or(path).canonicalize()?;
    let path = parent.join(path.file_name().unwrap_or_default());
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
pub async fn connect_to_path(path: &Path) -> Result<UnixStream, Error> {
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
    admit(stream, uid).map_err(Error::Peer)
}

pub fn listen_at_pipe(_pipe: &str) -> io::Result<Listener> {
    Err(super::foreign("npipe://"))
}

pub async fn connect_to_pipe(_pipe: &str) -> Result<UnixStream, Error> {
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

pub struct Listener {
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
        admit(stream, self.uid).map_err(Error::Peer)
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

/// Hands over `stream` when the kernel names the user `uid` at its other end.
fn admit(stream: UnixStream, uid: u32) -> io::Result<UnixStream> {
    let peer = stream.peer_cred().map(|credentials| credentials.uid());
    wire::admit(stream, peer, &uid)
}
