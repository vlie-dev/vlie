// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The address `--listen` names, and the daemon's listeners: the local
//! endpoint of its build, and that address for clients of other builds and
//! containers (`SPC-0755`).

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use vlie::daemon::{Control, ControlReply};
use vlie_ipc::{Address, Channel, Endpoint, Incoming, Listener, Message, Token};

/// Bound the number of unverified peers for each listener independently.
pub const MAX_PENDING_HANDSHAKES: usize = 64;

/// Where a daemon listens besides its local endpoint.
pub struct Listen {
    address: Option<Address>,
    /// Absolute, because the daemon runs in another directory.
    token_file: Option<PathBuf>,
    token: Option<Token>,
    roots: RootPolicy,
}

/// The daemon administrator's filesystem grants.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RootPolicy {
    /// Roots allowed for both local and addressed callers.
    pub allow: Vec<PathBuf>,
    /// Roots allowed for authenticated addressed callers.
    pub token: Vec<PathBuf>,
    /// Additional read-only library roots.
    pub libraries: Vec<PathBuf>,
}

impl RootPolicy {
    /// Validate, canonicalize and deduplicate the administrator's grants.
    ///
    /// # Errors
    /// Returns an error when a granted path cannot be resolved to a directory.
    pub fn canonicalize(&mut self) -> io::Result<()> {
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

    fn request(&self, address: Option<String>) -> Control {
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
    ///
    /// # Errors
    /// Rejects invalid addresses, tokens or root grants.
    pub fn new(
        address: Option<&OsStr>,
        token_file: Option<&OsStr>,
        mut roots: RootPolicy,
    ) -> Result<Self, String> {
        let address: Option<Address> = address
            .map(|address| {
                let text = address
                    .to_str()
                    .ok_or_else(|| format!("daemon address {address:?} is not valid UTF-8"))?;
                text.parse()
                    .map_err(|e: vlie_ipc::InvalidAddress| e.to_string())
            })
            .transpose()?;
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
                vlie_ipc::TOKEN_VAR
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
    pub fn to_args(&self) -> Vec<OsString> {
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

    /// The administrator grants after canonicalization.
    pub fn roots(&self) -> &RootPolicy {
        &self.roots
    }

    /// Address that supplements the local endpoint.
    pub fn address(&self) -> Option<&Address> {
        self.address.as_ref()
    }

    /// Binds the addressed listener, when configured.
    ///
    /// # Errors
    /// Returns listener binding errors with the requested address.
    pub async fn bind(&self) -> io::Result<Option<Listener>> {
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
    pub async fn is_served_by(&self, endpoint: &Endpoint) -> bool {
        if !matches!(self.ask(endpoint).await, Ok(ControlReply::Serves(true))) {
            return false;
        }
        match &self.address {
            Some(address) => vlie_ipc::connect_at(address, vlie::BUILD_ID, self.token.as_ref())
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
    pub fn taken(&self) -> io::Error {
        io::Error::other(
            "a daemon already runs with a different address, token, or root policy; \
             stop it with `vlie daemon stop` first",
        )
    }
}

/// How a client reached the daemon.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The local endpoint: the same user and build, in the same file system.
    Local,
    /// The `--listen` address: any build, and maybe another container.
    Address,
}

/// What the daemon listens on.
pub struct Listeners {
    local: BoundedListener,
    address: Option<BoundedListener>,
}

impl Listeners {
    /// Gives each listener its own independent handshake budget.
    pub fn new(local: Listener, address: Option<Listener>) -> Self {
        Self {
            local: BoundedListener::new(local),
            address: address.map(BoundedListener::new),
        }
    }

    /// The actual address of the TCP listener, if there is one.
    ///
    /// # Errors
    /// Returns an operating-system error if the address cannot be read.
    pub fn tcp_address(&self) -> io::Result<Option<std::net::SocketAddr>> {
        self.address
            .as_ref()
            .map_or(Ok(None), |address| address.listener.tcp_address())
    }

    /// Accepts the next admitted peer on either listener and its origin.
    pub async fn accept(&self) -> (Result<PendingHandshake, vlie_ipc::Error>, Origin) {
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

    /// Closes both listening endpoints.
    ///
    /// # Errors
    /// Returns any listener closing error.
    pub fn close(self) -> io::Result<()> {
        let address = self
            .address
            .map_or(Ok(()), |address| address.listener.close());
        self.local.listener.close().and(address)
    }
}

struct BoundedListener {
    listener: Listener,
    handshakes: Arc<Semaphore>,
}

impl BoundedListener {
    fn new(listener: Listener) -> Self {
        Self {
            listener,
            handshakes: Arc::new(Semaphore::new(MAX_PENDING_HANDSHAKES)),
        }
    }

    async fn accept(&self) -> Result<PendingHandshake, vlie_ipc::Error> {
        // Reserve before accepting so excess peers remain in the kernel queue.
        // Cancelling this accept also returns its reservation.
        let slot = Arc::clone(&self.handshakes)
            .acquire_owned()
            .await
            .map_err(io::Error::other)?;
        Ok(PendingHandshake {
            incoming: self.listener.accept().await?,
            slot,
        })
    }
}

/// One accepted peer, counted against its listener until the handshake ends.
pub struct PendingHandshake {
    incoming: Incoming,
    slot: OwnedSemaphorePermit,
}

impl PendingHandshake {
    /// Verifies the peer, releasing the admission permit on completion.
    ///
    /// # Errors
    /// Returns the IPC handshake error.
    pub async fn handshake(self) -> Result<Channel, vlie_ipc::Error> {
        let Self {
            incoming,
            slot: _slot,
        } = self;
        incoming.handshake().await
    }
}
