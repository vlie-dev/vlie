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
    address: Address,
    /// Absolute, because the daemon runs in another directory.
    token_file: Option<PathBuf>,
    token: Option<Token>,
}

impl Listen {
    /// Reads `--listen` and `--token-file`, or says why no daemon can listen
    /// that way.
    pub(crate) fn new(address: &OsStr, token_file: Option<&OsStr>) -> Result<Self, String> {
        let address: Address = address
            .to_string_lossy()
            .parse()
            .map_err(|e: vlie_ipc::InvalidAddress| e.to_string())?;
        let token_file = token_file
            .map(std::path::absolute)
            .transpose()
            .map_err(|e| e.to_string())?;
        let token = vlie::daemon::token(token_file.as_deref()).map_err(|e| e.to_string())?;
        if matches!(address, Address::Tcp { .. }) && token.is_none() {
            return Err(format!(
                "listening at {address} needs a token in {} or --token-file",
                vlie::daemon::TOKEN_VAR
            ));
        }
        Ok(Self {
            address,
            token_file,
            token,
        })
    }

    /// The arguments that hand this to another engine process.
    pub(super) fn to_args(&self) -> Vec<OsString> {
        let mut args = vec!["--listen".into(), self.address.to_string().into()];
        if let Some(file) = &self.token_file {
            args.extend(["--token-file".into(), file.clone().into_os_string()]);
        }
        args
    }

    pub(super) fn address(&self) -> &Address {
        &self.address
    }

    pub(super) async fn bind(&self) -> io::Result<Listener> {
        Listener::bind_at(&self.address, self.token.clone())
            .await
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", self.address)))
    }

    /// Whether the daemon behind `endpoint` serves the address with this
    /// token. Another daemon may answer the address, so that one is asked.
    pub(super) async fn is_served_by(&self, endpoint: &Endpoint) -> bool {
        matches!(self.ask(endpoint).await, Ok(ControlReply::Serves(true)))
            && vlie_ipc::connect_at(&self.address, crate::BUILD_ID, self.token.as_ref())
                .await
                .is_ok()
    }

    async fn ask(&self, endpoint: &Endpoint) -> Result<ControlReply, vlie_ipc::Error> {
        let mut channel = endpoint.connect().await?;
        let request = Control::Serves(self.address.to_string());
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
        io::Error::other(format!(
            "a daemon already runs without {} or with another token; \
             stop it with `vlie daemon stop` first",
            self.address
        ))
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
