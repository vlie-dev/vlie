// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The address `--listen` names, and the daemon's listeners: the local
//! endpoint of its build, and that address for clients of other builds and
//! containers (`SPC-0755`).

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;

use vlie::daemon::{Control, ControlReply};
use vlie_ipc::{Address, Endpoint, Incoming, Listener, Message, Token};

/// Where a daemon listens besides its local endpoint.
pub(crate) struct Listen {
    address: Option<Address>,
    /// Absolute, because the daemon runs in another directory.
    token_file: Option<PathBuf>,
    token: Option<Token>,
    pub(super) roots: RootPolicy,
}

/// The daemon administrator's filesystem grants.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RootPolicy {
    pub(crate) allow: Vec<PathBuf>,
    pub(crate) token: Vec<PathBuf>,
    pub(crate) libraries: Vec<PathBuf>,
}

impl RootPolicy {
    fn canonicalize(&mut self) -> io::Result<()> {
        for roots in [&mut self.allow, &mut self.token, &mut self.libraries] {
            for root in roots.iter_mut() {
                *root = root.canonicalize()?;
                if !root.is_dir() {
                    return Err(io::Error::other(format!(
                        "{} is not a directory",
                        root.display()
                    )));
                }
            }
            roots.sort();
            roots.dedup();
        }
        Ok(())
    }

    pub(super) fn request(&self, address: Option<String>) -> Control {
        let paths = |roots: &[PathBuf]| {
            roots
                .iter()
                .map(|root| root.as_os_str().to_owned())
                .collect()
        };
        Control::Serves {
            address,
            allow_roots: paths(&self.allow),
            token_roots: paths(&self.token),
            library_roots: paths(&self.libraries),
        }
    }
}

impl Listen {
    /// Reads `--listen` and `--token-file`, or says why no daemon can listen
    /// that way.
    pub(crate) fn new(
        address: Option<&OsStr>,
        token_file: Option<&OsStr>,
        mut roots: RootPolicy,
    ) -> Result<Self, String> {
        let address: Option<Address> = address
            .map(|address| address.to_string_lossy().parse())
            .transpose()
            .map_err(|e: vlie_ipc::InvalidAddress| e.to_string())?;
        roots.canonicalize().map_err(|error| error.to_string())?;
        if !roots.token.is_empty() && !matches!(address, Some(Address::Tcp { .. })) {
            return Err("--token-root requires a TCP listener".into());
        }
        let token_file = token_file
            .map(std::path::absolute)
            .transpose()
            .map_err(|e| e.to_string())?;
        let token = vlie::daemon::token(token_file.as_deref()).map_err(|e| e.to_string())?;
        if matches!(address, Some(Address::Tcp { .. })) && token.is_none() {
            return Err(format!(
                "listening at a TCP address needs a token in {} or --token-file",
                vlie::daemon::TOKEN_VAR
            ));
        }
        Ok(Self {
            address,
            token_file,
            token,
            roots,
        })
    }

    /// The arguments that hand this to another engine process.
    pub(super) fn to_args(&self) -> Vec<OsString> {
        let mut args = Vec::new();
        if let Some(address) = &self.address {
            args.extend(["--listen".into(), address.to_string().into()]);
        }
        for (flag, roots) in [
            ("--allow-root", &self.roots.allow),
            ("--token-root", &self.roots.token),
            ("--allow-library-root", &self.roots.libraries),
        ] {
            for root in roots {
                args.extend([flag.into(), root.as_os_str().to_owned()]);
            }
        }
        if let Some(file) = &self.token_file {
            args.extend(["--token-file".into(), file.clone().into_os_string()]);
        }
        args
    }

    pub(super) fn address(&self) -> Option<&Address> {
        self.address.as_ref()
    }

    pub(super) async fn bind(&self) -> io::Result<Option<Listener>> {
        let Some(address) = &self.address else {
            return Ok(None);
        };
        Listener::bind_at(address, self.token.clone())
            .await
            .map(Some)
            .map_err(|e| io::Error::new(e.kind(), format!("{address}: {e}")))
    }

    /// Whether the daemon behind `endpoint` serves the address with this
    /// token. Another daemon may answer the address, so that one is asked.
    pub(super) async fn is_served_by(&self, endpoint: &Endpoint) -> bool {
        if !matches!(self.ask(endpoint).await, Ok(ControlReply::Serves(true))) {
            return false;
        }
        match &self.address {
            Some(address) => vlie_ipc::connect_at(address, crate::BUILD_ID, self.token.as_ref())
                .await
                .is_ok(),
            None => true,
        }
    }

    async fn ask(&self, endpoint: &Endpoint) -> Result<ControlReply, vlie_ipc::Error> {
        let mut channel = endpoint.connect().await?;
        let request = self
            .roots
            .request(self.address.as_ref().map(ToString::to_string));
        channel
            .send(&Message::Request {
                id: vlie::daemon::CALL_ID,
                method: vlie::daemon::CONTROL_METHOD.to_owned(),
                payload: vlie::daemon::to_payload(&request)?,
            })
            .await?;
        match channel.receive().await? {
            Some(Message::Response { payload, .. }) => vlie::daemon::from_payload(&payload),
            _ => Err(vlie_ipc::Error::Closed),
        }
    }

    /// Why a running daemon without this address can't take it on.
    pub(super) fn taken(&self) -> io::Error {
        io::Error::other(
            "a daemon already runs with a different address, token, or root policy; \
             stop it with `vlie daemon stop` first",
        )
    }
}

/// How a client reached the daemon.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    /// The local endpoint: the same user and build, in the same file system.
    Local,
    /// The `--listen` address: any build, and maybe another container.
    Address,
}

/// What the daemon listens on.
pub(super) struct Listeners {
    pub(super) local: Listener,
    pub(super) address: Option<Listener>,
}

impl Listeners {
    pub(super) async fn accept(&self) -> (Result<Incoming, vlie_ipc::Error>, Origin) {
        let address = async {
            match &self.address {
                Some(listener) => listener.accept().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            incoming = self.local.accept() => (incoming, Origin::Local),
            incoming = address => (incoming, Origin::Address),
        }
    }

    pub(super) fn close(self) -> io::Result<()> {
        let address = self.address.map_or(Ok(()), Listener::close);
        self.local.close().and(address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_policy_canonicalizes_deduplicates_and_requires_directories() {
        let root = tempfile::tempdir().unwrap();
        let canonical = root.path().canonicalize().unwrap();
        let mut policy = RootPolicy {
            allow: vec![root.path().to_path_buf(), root.path().join(".")],
            ..RootPolicy::default()
        };
        policy.canonicalize().unwrap();
        assert_eq!(policy.allow, [canonical]);
        let file = root.path().join("file");
        std::fs::write(&file, "").unwrap();
        policy.libraries.push(file);
        assert!(
            policy
                .canonicalize()
                .unwrap_err()
                .to_string()
                .contains("not a directory")
        );
    }

    #[test]
    fn listener_rejects_malformed_addresses_and_invalid_token_roots() {
        assert!(
            Listen::new(
                Some(OsStr::new("invalid-address")),
                None,
                RootPolicy::default()
            )
            .is_err()
        );
        let root = tempfile::tempdir().unwrap();
        let policy = RootPolicy {
            token: vec![root.path().to_path_buf()],
            ..RootPolicy::default()
        };
        let result = Listen::new(None, None, policy);
        assert_eq!(
            result.err().as_deref(),
            Some("--token-root requires a TCP listener")
        );
    }
}
