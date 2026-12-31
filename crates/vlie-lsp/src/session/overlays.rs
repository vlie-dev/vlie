// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Connection-owned buffer text and the shared workspace's chosen view.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gen_lsp_types::Uri;
use rustc_hash::FxHashMap;

use crate::position::Encoding;
use vlie_common::ContentHash;

pub(crate) struct Buffer {
    pub(crate) text: Arc<str>,
    pub(crate) hash: ContentHash,
    pub(crate) changed: u64,
    pub(crate) document: Document,
}

/// Protocol coordinates of one connection's buffer.
#[derive(Clone)]
pub(crate) struct Document {
    pub(crate) uri: Uri,
    pub(crate) version: i32,
    pub(crate) encoding: Encoding,
}

/// Open buffers keyed by canonical file and connection. The most recently
/// changed unsaved buffer supplies workspace text; saved buffers do not
/// displace a different unsaved buffer.
#[derive(Default)]
pub(crate) struct Overlays {
    files: FxHashMap<PathBuf, FxHashMap<u64, Buffer>>,
    sequence: u64,
}

impl Overlays {
    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }

    pub(crate) fn set(&mut self, owner: u64, path: PathBuf, text: Arc<str>, document: Document) {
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

    pub(crate) fn owned(&self, owner: u64, path: &Path) -> Option<Arc<str>> {
        Some(self.files.get(path)?.get(&owner)?.text.clone())
    }

    pub(crate) fn selected(&self, path: &Path, disk: ContentHash) -> Option<Arc<str>> {
        self.files
            .get(path)?
            .values()
            .max_by_key(|buffer| (buffer.hash != disk, buffer.changed))
            .map(|buffer| buffer.text.clone())
    }

    pub(crate) fn remove(&mut self, owner: u64, path: &Path) {
        if let Some(buffers) = self.files.get_mut(path) {
            if buffers.remove(&owner).is_some() {
                self.sequence += 1;
            }
            if buffers.is_empty() {
                self.files.remove(path);
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Every connection's buffer with its owner and cached content hash, the
    /// least recently changed first.
    pub(crate) fn snapshot(&self) -> Vec<(u64, PathBuf, Arc<str>, ContentHash)> {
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

    pub(crate) fn documents(&self) -> impl Iterator<Item = (u64, &Path, &Buffer)> {
        self.files.iter().flat_map(|(path, buffers)| {
            buffers
                .iter()
                .map(move |(&owner, buffer)| (owner, path.as_path(), buffer))
        })
    }
}
