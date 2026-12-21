// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Core types for the VFS.

use std::sync::Arc;

use vlie_common::{ContentHash, FileId, Undecodable};

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// Language determination (controls which parser frontend to use).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum FileLanguage {
    #[default]
    Unknown,
    Java,
    Kotlin,
    KotlinScript,
    Groovy,
}

impl FileLanguage {
    pub fn from_extension(ext: &str) -> Self {
        match ext {
            "java" => Self::Java,
            "kt" => Self::Kotlin,
            "kts" => Self::KotlinScript,
            "groovy" | "gradle" => Self::Groovy,
            _ => Self::Unknown,
        }
    }

    pub fn from_path(path: &std::path::Path) -> Self {
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(Self::from_extension)
            .unwrap_or(Self::Unknown)
    }
}

/// Source of a file's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum FileSource {
    Disk,
    Overlay,
    Generated,
    Virtual,
}

/// File content state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileContent {
    Loaded(Arc<str>),
    Lazy,
    /// The file is gone from disk.
    Deleted,
    /// The file exceeds the configured per-file size limit (REQ-1089).
    TooLarge,
}

impl FileContent {
    pub fn is_loaded(&self) -> bool {
        matches!(self, Self::Loaded(_))
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Loaded(s) => s,
            _ => "",
        }
    }
}

/// Metadata and content for a single file in the VFS.
#[derive(Debug, Clone)]
pub struct VfsEntry {
    pub content: FileContent,
    pub hash: ContentHash,
    pub source: FileSource,
    pub language: FileLanguage,
    pub version: u32,
    pub disk_mtime: Option<std::time::SystemTime>,
    /// The byte sequences the file's encoding couldn't map when it was last
    /// read from disk (REQ-8269).
    pub undecodable: Option<Arc<Undecodable>>,
}

impl VfsEntry {
    pub fn new(
        content: FileContent,
        hash: ContentHash,
        source: FileSource,
        language: FileLanguage,
    ) -> Self {
        Self {
            content,
            hash,
            source,
            language,
            version: 1,
            disk_mtime: None,
            undecodable: None,
        }
    }

    pub fn with_mtime(mut self, mtime: std::time::SystemTime) -> Self {
        self.disk_mtime = Some(mtime);
        self
    }
}

/// A raw file event from any source.
#[derive(Debug, Clone)]
pub struct RawFileEvent {
    pub path: std::path::PathBuf,
    pub kind: ChangeKind,
}

/// What an editor does to a file's overlay, which the thread that owns the
/// VFS applies: the sender holds no VFS, so the overlay is installed or
/// removed where disk events for the file are validated (REQ-1085).
#[derive(Debug, Clone)]
pub enum OverlayEdit {
    /// The editor's text replaces the file's until the overlay is cleared.
    Set {
        /// The file, or one of its views.
        file: FileId,
        /// The editor's text.
        content: Arc<str>,
    },
    /// The editor closed the file, which reverts to what the disk holds.
    Clear {
        /// The file, or one of its views.
        file: FileId,
    },
}

/// A change a [`crate::ChangePipeline`] takes: an editor's, or the disk's.
#[derive(Debug)]
pub enum ChangeEvent {
    Overlay(OverlayEdit),
    Disk(RawFileEvent),
}

/// Kind of file change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Created,
    Modified,
    Deleted,
}
