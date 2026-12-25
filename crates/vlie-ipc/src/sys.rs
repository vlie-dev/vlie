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
pub(crate) use unix::{Address, Listener, Stream};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{Address, Listener, Stream};

pub(crate) trait LocalAddress: Sized {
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
    async fn connect(&self) -> Result<Stream, Error>;
    async fn probe(&self) -> io::Result<EndpointState>;
}

pub(crate) trait LocalListener {
    async fn accept(&self) -> Result<Stream, Error>;
    fn close(self) -> io::Result<()>;
}
