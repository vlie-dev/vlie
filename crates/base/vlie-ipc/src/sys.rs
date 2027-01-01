// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::{EndpointState, Error};

/// Avoid spinning on a full listener queue while allowing prompt local retries.
const CONNECT_RETRY_DELAY: Duration = Duration::from_millis(10);

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{Address, Listener};
#[cfg(unix)]
pub use unix::{connect_to_path, listen_at_path};
#[cfg(unix)]
pub use unix::{connect_to_pipe, listen_at_pipe};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Address, Listener};
#[cfg(windows)]
pub use windows::{connect_to_path, listen_at_path};
#[cfg(windows)]
pub use windows::{connect_to_pipe, listen_at_pipe};
#[cfg(all(windows, feature = "test-utils"))]
pub use windows::{local_app_data, user_descriptor};

/// The error for an address form the platform has no transport for.
fn foreign(form: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{form} addresses don't work on this platform"),
    )
}

pub trait LocalAddress: Sized {
    type Stream;
    /// The address in the directory the platform keeps for the user, whatever the environment
    /// says. `name` holds only lowercase hexadecimal digits.
    fn new(name: &str) -> io::Result<Self>;
    /// The address whose run directory is in `parent`, an absolute path.
    fn in_directory(name: &str, parent: &Path) -> io::Result<Self>;
    fn run_dir(&self) -> &Path;
    fn create_run_dir(&self) -> io::Result<()>;
    /// The path of this build's file with `extension` in the run directory.
    fn file(&self, extension: &str) -> PathBuf;
    fn bind(&self) -> io::Result<Listener>;
    fn connect(&self) -> impl Future<Output = Result<Self::Stream, Error>>;
    fn probe(&self) -> impl Future<Output = io::Result<EndpointState>>;
}

pub trait LocalListener {
    type Stream;
    fn accept(&self) -> impl Future<Output = Result<Self::Stream, Error>>;
    fn close(self) -> io::Result<()>;
}
