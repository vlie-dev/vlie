// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Folders on disk, the session that indexes them, and the daemon it shares
//! content with.

use std::path::{Path, PathBuf};
use std::time::Instant;

use vlie_lsp_delivery::window::Progress;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_workspace_indexing::{PublishedRoot, Scan, Scanned, attach_folder, scan_sources};
use vlie_salsa::{Db as _, SourceFile, VlieDatabase};
use vlie_test_mocks::lsp_indexing::MockWorkspaceSharing;
use vlie_vfs::Vfs;
use vlie_workspace::{BootstrapReport, InternerPartition, SessionRetention, TenantId};

pub use vlie_test_mocks::lsp_indexing::MockWorkspaceSharing as Daemon;

/// A directory that holds folders and the cache of their stores.
pub struct Disk {
    pub base: PathBuf,
    _dir: tempfile::TempDir,
}

impl Disk {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        Disk {
            base: dir.path().canonicalize().unwrap(),
            _dir: dir,
        }
    }

    /// Write `files`, each a path below the base and its text.
    pub fn of(files: &[(&str, &str)]) -> Self {
        let disk = Disk::new();
        for (path, text) in files {
            disk.write(path, text);
        }
        disk
    }

    pub fn write(&self, path: &str, text: &str) -> PathBuf {
        let path = self.base.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    pub fn folder(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    pub fn cache(&self) -> PathBuf {
        self.base.join("cache")
    }
}

/// A progress the client sees nothing of.
pub fn unreported() -> Progress {
    Progress::unreported(Client::closed(std::sync::Arc::default()))
}

/// The scan that ended complete.
pub fn done(scanned: Scanned) -> Scan {
    match scanned {
        Scanned::Done(scan) => scan,
        Scanned::Cancelled(_) => panic!("no one cancelled it"),
        Scanned::Failed { message, .. } => panic!("{message}"),
    }
}

/// The partition of the content of `folder`.
pub fn partition(folder: &Path) -> InternerPartition {
    InternerPartition::new(TenantId::LOCAL, vlie_workspace::repo_group_id(folder))
}

/// The database of one session and what it keeps of its folders.
#[derive(Default)]
pub struct Session {
    pub db: VlieDatabase,
    pub vfs: Vfs,
    pub retentions: Vec<SessionRetention>,
    pub published: Vec<PublishedRoot>,
}

impl Session {
    /// Read `roots`, with the sharing of `daemon`, where it has one.
    pub fn scan(
        &self,
        disk: &Disk,
        roots: &[PathBuf],
        daemon: Option<&MockWorkspaceSharing>,
    ) -> Scan {
        done(scan_sources(
            roots.to_vec(),
            &self.vfs.disk_reader(),
            &disk.cache(),
            daemon.map(|daemon| &daemon.sharing),
            unreported(),
            Instant::now(),
        ))
    }

    /// Install what `scan` read, and answer what each folder reported and
    /// its store.
    pub fn attach(&mut self, scan: Scan, daemon: Option<&Daemon>) -> Vec<BootstrapReport> {
        scan.scans
            .into_iter()
            .map(|(_, folder)| {
                attach_folder(
                    &mut self.db,
                    &mut self.vfs,
                    folder,
                    daemon.map(|daemon| daemon.sharing.clone()),
                    &mut self.retentions,
                    &mut self.published,
                )
            })
            .collect()
    }

    /// Read and install `roots`.
    pub fn index(&mut self, disk: &Disk, roots: &[PathBuf], daemon: Option<&Daemon>) {
        let scan = self.scan(disk, roots, daemon);
        self.attach(scan, daemon);
    }

    /// The source at `path`.
    pub fn source(&self, path: &Path) -> SourceFile {
        self.db.lookup_file(self.vfs.lookup(path).unwrap()).unwrap()
    }

    pub fn text(&self, path: &Path) -> String {
        self.source(path).content(&self.db).to_string()
    }

    /// The paths of the workspace's files below `base`, in order.
    pub fn members(&self, base: &Path) -> Vec<String> {
        let workspace = self.db.workspace().unwrap();
        let mut members: Vec<_> = workspace
            .files(&self.db)
            .iter()
            .map(|&file| {
                let path = self.vfs.file_path(file).strip_prefix(base).unwrap();
                path.to_str().unwrap().to_owned()
            })
            .collect();
        members.sort();
        members
    }
}
