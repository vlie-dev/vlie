// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where a daemon listens besides the default local endpoint, and what a caller
//! proves to reach it over TCP.

use std::fmt;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use subtle::ConstantTimeEq as _;

/// The prefix of every Windows named pipe.
const PIPE_PREFIX: &str = r"\\.\pipe\";

/// A daemon address as `VLIE_DAEMON_ADDRESS`, `--daemon-addr` and `--listen` take it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    /// `unix:///path/vlied.sock`, a Unix domain socket.
    Unix(PathBuf),
    /// `npipe://\\.\pipe\name`, a Windows named pipe.
    Pipe(String),
    /// `tcp://host:port`. An IPv6 host is written in brackets.
    Tcp {
        /// A host name or address, without brackets.
        host: String,
        /// The port; `0` lets a listener take a free one.
        port: u16,
    },
}

/// Why a text is no daemon address.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "invalid daemon address \"{0}\": expected unix:///path, npipe://\\\\.\\pipe\\name or tcp://host:port"
)]
pub struct InvalidAddress(String);

impl FromStr for Address {
    type Err = InvalidAddress;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || InvalidAddress(text.to_owned());
        if let Some(path) = text.strip_prefix("unix://") {
            return if path.starts_with('/') && path.len() > 1 {
                Ok(Self::Unix(path.into()))
            } else {
                Err(invalid())
            };
        }
        if let Some(pipe) = text.strip_prefix("npipe://") {
            return match pipe.strip_prefix(PIPE_PREFIX) {
                Some(name) if !name.is_empty() => Ok(Self::Pipe(pipe.to_owned())),
                _ => Err(invalid()),
            };
        }
        let (host, port) = text
            .strip_prefix("tcp://")
            .and_then(|rest| rest.rsplit_once(':'))
            .ok_or_else(invalid)?;
        let port = port.parse().map_err(|_| invalid())?;
        let host = match host.strip_prefix('[') {
            Some(rest) => rest.strip_suffix(']').ok_or_else(invalid)?,
            None if host.contains(':') => return Err(invalid()),
            None => host,
        };
        if host.is_empty() || host.contains('/') {
            return Err(invalid());
        }
        Ok(Self::Tcp {
            host: host.to_owned(),
            port,
        })
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unix(path) => write!(f, "unix://{}", path.display()),
            Self::Pipe(pipe) => write!(f, "npipe://{pipe}"),
            Self::Tcp { host, port } if host.contains(':') => write!(f, "tcp://[{host}]:{port}"),
            Self::Tcp { host, port } => write!(f, "tcp://{host}:{port}"),
        }
    }
}

/// The bearer token of a TCP listener and its clients. Its `Debug` form hides it.
#[derive(Clone)]
pub struct Token(Arc<str>);

impl Token {
    /// A token from `text` without its surrounding white space, or `None` when nothing is left.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        (!text.is_empty()).then(|| Self(Arc::from(text)))
    }

    /// The token a file holds.
    ///
    /// # Errors
    ///
    /// Returns an error if the file can't be read, or holds only white space.
    pub fn from_file(path: &Path) -> io::Result<Self> {
        let named = |kind, what: &dyn fmt::Display| {
            io::Error::new(kind, format!("token file {}: {what}", path.display()))
        };
        let text = std::fs::read_to_string(path).map_err(|e| named(e.kind(), &e))?;
        Self::new(&text).ok_or_else(|| named(ErrorKind::InvalidData, &"it is empty"))
    }

    pub(crate) fn text(&self) -> &str {
        &self.0
    }

    /// Whether `offered` is this token, compared in time that depends on the lengths only.
    pub(crate) fn matches(&self, offered: &str) -> bool {
        self.0.as_bytes().ct_eq(offered.as_bytes()).into()
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_forms_parse_and_print() {
        for text in [
            "unix:///run/vlie/vlied.sock",
            r"npipe://\\.\pipe\vlied",
            "tcp://host.docker.internal:7450",
            "tcp://127.0.0.1:0",
            "tcp://[::1]:7450",
        ] {
            assert_eq!(text.parse::<Address>().unwrap().to_string(), text);
        }
        for text in [
            "",
            "elsewhere:1",
            "unix://",
            "unix://relative/vlied.sock",
            r"npipe://\\.\pipe\",
            "npipe://vlied",
            "tcp://host",
            "tcp://:1",
            "tcp://host:65536",
            "tcp://::1:80",
            "tcp://[::1:80",
            "tcp://host/x:1",
        ] {
            let error = text.parse::<Address>().unwrap_err().to_string();
            assert!(error.contains(&format!("\"{text}\"")), "{error}");
        }
    }

    #[test]
    fn a_token_is_trimmed_hidden_and_compared_whole() {
        let token = Token::new(" secret\n").unwrap();
        assert!(token.matches("secret"));
        for other in ["", "secre", "secrets", "Secret"] {
            assert!(!token.matches(other), "{other:?}");
        }
        assert_eq!(format!("{token:?}"), "Token(..)");
        assert!(Token::new(" \n").is_none());
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("token");
        std::fs::write(&file, "secret\n").unwrap();
        assert!(Token::from_file(&file).unwrap().matches("secret"));
        std::fs::write(&file, "\n").unwrap();
        assert!(Token::from_file(&file).is_err());
        assert!(Token::from_file(&directory.path().join("absent")).is_err());
    }
}
