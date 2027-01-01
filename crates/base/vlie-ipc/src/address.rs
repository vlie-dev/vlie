// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where a daemon listens besides the default local endpoint, and what a caller
//! proves to reach it over TCP.

use std::fmt;
use std::io::{self, ErrorKind, Read as _};
use std::net::Ipv6Addr;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use subtle::ConstantTimeEq as _;

use crate::wire::MAX_HELLO;

// Leave space for the calling build's identity and the version range.
const MAX_TOKEN_BYTES: usize = MAX_HELLO - 1024;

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

impl Address {
    fn is_valid(&self) -> bool {
        match self {
            Self::Unix(path) => valid_unix_path(path),
            Self::Pipe(pipe) => strip_prefix_ascii_case(pipe, PIPE_PREFIX)
                .is_some_and(|name| !name.is_empty() && !name.contains(['\0', '\\', '/'])),
            Self::Tcp { host, .. } => valid_host(host),
        }
    }

    pub(crate) fn validate(&self) -> io::Result<()> {
        if self.is_valid() {
            Ok(())
        } else {
            Err(io::Error::new(
                ErrorKind::InvalidInput,
                InvalidAddress(self.to_string()),
            ))
        }
    }

    /// Generated endpoint names belong exclusively to build-matched listeners.
    pub(crate) fn validate_listener_namespace(&self) -> io::Result<()> {
        let reserved = match self {
            Self::Unix(path) => {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        strip_prefix_ascii_case(name, "vlied-")
                            .is_some_and(|stem| is_hex(stem.split('.').next().unwrap_or(""), 32))
                    })
            }
            Self::Pipe(pipe) => strip_prefix_ascii_case(pipe, PIPE_PREFIX)
                .and_then(|name| strip_prefix_ascii_case(name, "vlied-"))
                .is_some_and(is_local_pipe_name),
            Self::Tcp { .. } => false,
        };
        if reserved {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "the address is reserved for a build's local daemon endpoint",
            ));
        }
        Ok(())
    }
}

pub(crate) fn valid_unix_path(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.starts_with(b"/")
        && !bytes.contains(&0)
        && !matches!(
            bytes.rsplit(|byte| *byte == b'/').next(),
            None | Some(b"" | b"." | b"..")
        )
}

fn valid_host(host: &str) -> bool {
    if host.is_empty()
        || host.contains(['/', '\\', '[', ']', '@', '?', '#'])
        || host.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    if host.contains(':') {
        let address = match host.split_once('%') {
            Some((address, zone)) if !zone.is_empty() && !zone.contains(['%', ':']) => address,
            Some(_) => return false,
            None => host,
        };
        address.parse::<Ipv6Addr>().is_ok()
    } else {
        true
    }
}

fn strip_prefix_ascii_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (head, tail) = text.split_at_checked(prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then_some(tail)
}

fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_local_pipe_name(name: &str) -> bool {
    let Some((sid, digest)) = name.rsplit_once('-') else {
        return false;
    };
    // Custom runtime directories append a second, shorter digest to the pipe name.
    let (sid, digest) = if is_hex(digest, 16) {
        let Some(parts) = sid.rsplit_once('-') else {
            return false;
        };
        parts
    } else {
        (sid, digest)
    };
    strip_prefix_ascii_case(sid, "s-").is_some_and(|rest| !rest.is_empty()) && is_hex(digest, 32)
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
        let address = if let Some(path) = text.strip_prefix("unix://") {
            Self::Unix(path.into())
        } else if let Some(pipe) = text.strip_prefix("npipe://") {
            Self::Pipe(pipe.to_owned())
        } else {
            let (host, port) = text
                .strip_prefix("tcp://")
                .and_then(|rest| rest.rsplit_once(':'))
                .ok_or_else(invalid)?;
            let host = match host.strip_prefix('[') {
                Some(rest) => rest
                    .strip_suffix(']')
                    .filter(|host| host.contains(':'))
                    .ok_or_else(invalid)?,
                None if host.contains(':') => return Err(invalid()),
                None => host,
            };
            Self::Tcp {
                host: host.to_owned(),
                port: port.parse().map_err(|_| invalid())?,
            }
        };
        address.is_valid().then_some(address).ok_or_else(invalid)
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
    /// Returns an error if the file can't be read, is not a regular file, exceeds 4 KiB,
    /// holds only white space, or contains a token longer than 3 KiB.
    pub fn from_file(path: &Path) -> io::Result<Self> {
        let named = |kind, what: &dyn fmt::Display| {
            io::Error::new(kind, format!("token file {}: {what}", path.display()))
        };
        // A FIFO can otherwise block startup before the handshake deadline starts.
        #[cfg(unix)]
        let file = rustix::fs::open(
            path,
            rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::CLOEXEC | rustix::fs::OFlags::NONBLOCK,
            rustix::fs::Mode::empty(),
        )
        .map(std::fs::File::from)
        .map_err(io::Error::from);
        #[cfg(not(unix))]
        let file = std::fs::File::open(path);
        let file = file.map_err(|e| named(e.kind(), &e))?;
        if !file.metadata().map_err(|e| named(e.kind(), &e))?.is_file() {
            return Err(named(ErrorKind::InvalidData, &"it is not a regular file"));
        }
        let mut bytes = Vec::new();
        file.take(MAX_HELLO as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| named(e.kind(), &e))?;
        if bytes.len() > MAX_HELLO {
            return Err(named(ErrorKind::InvalidData, &"it exceeds 4 KiB"));
        }
        let text = String::from_utf8(bytes).map_err(|e| named(ErrorKind::InvalidData, &e))?;
        let token =
            Self::new(&text).ok_or_else(|| named(ErrorKind::InvalidData, &"it is empty"))?;
        token
            .validate_length()
            .map_err(|e| named(ErrorKind::InvalidData, &e))?;
        Ok(token)
    }

    pub(crate) fn validate_length(&self) -> io::Result<()> {
        if self.0.len() > MAX_TOKEN_BYTES {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "the TCP token exceeds 3 KiB",
            ));
        }
        Ok(())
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
    fn address_syntax_rejects_malformed_hosts_and_nul_paths() {
        for text in [
            "tcp://[host]:80",
            "tcp://[127.0.0.1]:80",
            "tcp://[not::ipv6]:80",
            "tcp://host]:80",
            "tcp://[::1]]:80",
            "tcp://host name:80",
            "tcp://host\0name:80",
            "unix:///path\0suffix",
            "unix:///path/",
            "unix:///path/.",
            "unix:///path/..",
            "npipe://\\\\.\\pipe\\name\0suffix",
            r"npipe://\\another-host\pipe\name",
            r"npipe://\\.\pipe\name\child",
        ] {
            assert!(text.parse::<Address>().is_err(), "{text:?}");
        }
        for text in [
            "tcp://[2001:db8::1]:80",
            "tcp://[fe80::1%3]:80",
            "tcp://[fe80::1%eth0]:80",
            "tcp://host-name:80",
            "unix:///path with space",
            r"npipe://\\.\PIPE\name",
        ] {
            assert_eq!(text.parse::<Address>().unwrap().to_string(), text);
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

    #[test]
    fn token_file_contents_have_a_bounded_size() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("token");
        let secret = "x".repeat(3 * 1024);
        std::fs::write(&file, format!("{secret}\n")).unwrap();
        assert!(Token::from_file(&file).unwrap().matches(&secret));
        std::fs::write(&file, format!("{secret}{}", " ".repeat(1024))).unwrap();
        assert!(Token::from_file(&file).unwrap().matches(&secret));

        std::fs::write(&file, format!("{secret}x")).unwrap();
        let error = Token::from_file(&file).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(error.to_string().contains("token"));
        assert!(Token::from_file(directory.path()).is_err());
        #[cfg(unix)]
        {
            let fifo = directory.path().join("fifo");
            assert!(
                std::process::Command::new("mkfifo")
                    .arg(&fifo)
                    .status()
                    .unwrap()
                    .success()
            );
            let error = Token::from_file(&fifo).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidData);
        }

        // A complete UTF-8 payload crosses the byte cap in the middle of
        // a four-byte scalar. Its size, rather than decoding, is the error.
        std::fs::write(&file, format!("{}😀", "x".repeat(MAX_HELLO))).unwrap();
        let error = Token::from_file(&file).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(error.to_string().contains("exceeds 4 KiB"), "{error}");
        std::fs::write(&file, [0xff]).unwrap();
        assert_eq!(
            Token::from_file(&file).unwrap_err().kind(),
            ErrorKind::InvalidData
        );

        std::fs::write(&file, format!("{secret}{}", " ".repeat(1025))).unwrap();
        let error = Token::from_file(&file).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(error.to_string().contains("token"));
    }
}
