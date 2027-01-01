// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Connection-owned buffer text and the shared workspace's chosen view.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gen_lsp_types::Uri;
use rustc_hash::FxHashMap;

use vlie_lsp_protocol::position::Encoding;
use vlie_core::ContentHash;

pub struct Buffer {
    pub text: Arc<str>,
    pub hash: ContentHash,
    pub changed: u64,
    pub document: Document,
}

/// Protocol coordinates of one connection's buffer.
#[derive(Clone)]
pub struct Document {
    pub uri: Uri,
    pub version: i32,
    pub encoding: Encoding,
}

/// Open buffers keyed by canonical file and connection. The most recently
/// changed unsaved buffer supplies workspace text; saved buffers do not
/// displace a different unsaved buffer.
#[derive(Default)]
pub struct Overlays {
    files: FxHashMap<PathBuf, FxHashMap<u64, Buffer>>,
    sequence: u64,
}

impl Overlays {
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn set(&mut self, owner: u64, path: PathBuf, text: Arc<str>, document: Document) {
        self.sequence += 1;
        let hash = ContentHash::of(&text);
        self.files.entry(path).or_default().insert(
            owner,
            Buffer {
                text,
                hash,
                changed: self.sequence,
                document,
            },
        );
    }

    pub fn owned(&self, owner: u64, path: &Path) -> Option<Arc<str>> {
        Some(self.files.get(path)?.get(&owner)?.text.clone())
    }

    pub fn selected(&self, path: &Path, disk: ContentHash) -> Option<Arc<str>> {
        self.files
            .get(path)?
            .values()
            .max_by_key(|buffer| (buffer.hash != disk, buffer.changed))
            .map(|buffer| buffer.text.clone())
    }

    pub fn remove(&mut self, owner: u64, path: &Path) {
        if let Some(buffers) = self.files.get_mut(path) {
            if buffers.remove(&owner).is_some() {
                self.sequence += 1;
            }
            if buffers.is_empty() {
                self.files.remove(path);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Every connection's buffer with its owner and cached content hash, the
    /// least recently changed first.
    pub fn snapshot(&self) -> Vec<(u64, PathBuf, Arc<str>, ContentHash)> {
        let mut buffers: Vec<_> = self
            .files
            .iter()
            .flat_map(|(path, buffers)| {
                buffers
                    .iter()
                    .map(move |(&owner, buffer)| (owner, path, buffer))
            })
            .collect();
        buffers.sort_by_key(|(_, _, buffer)| buffer.changed);
        buffers
            .into_iter()
            .map(|(owner, path, buffer)| (owner, path.clone(), buffer.text.clone(), buffer.hash))
            .collect()
    }

    pub fn documents(&self) -> impl Iterator<Item = (u64, &Path, &Buffer)> {
        self.files.iter().flat_map(|(path, buffers)| {
            buffers
                .iter()
                .map(move |(&owner, buffer)| (owner, path.as_path(), buffer))
        })
    }
}
