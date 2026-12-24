// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;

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
    fn new(build: &str) -> io::Result<Self>;
    fn bind(&self) -> io::Result<Listener>;
    async fn connect(&self) -> Result<Stream, Error>;
    async fn probe(&self) -> io::Result<EndpointState>;
}

pub(crate) trait LocalListener {
    async fn accept(&self) -> Result<Stream, Error>;
}
