// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The store's tables and the key layouts callers build for them.

/// One database of the store.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Table {
    /// The item tree of each workspace file content.
    ItemTree,
    /// One class index per archive content hash and optional target release.
    DeclIndex,
    /// The word filter of each file content, for find references (ADR-0452).
    WordIndex,
    /// The trigram set of each file content, for text search (ADR-0452).
    Trigrams,
    /// Each workspace file's outline symbols, for the declaration index
    /// (ADR-0452).
    Symbols,
    /// The declaration hash of each file content, for the workspace
    /// declaration fingerprint (ADR-0452).
    DeclarationHash,
    /// The workspace type index entries each file contributes.
    TypeIndex,
    /// Library class stubs, keyed by archive hash and class path.
    Stubs,
    /// Each file’s resolved usages and the declaration stamp they were
    /// resolved under.
    Usage,
    /// The measured inference wall time of each function body and file,
    /// keyed by content hash, which orders the next batch's work.
    BodyCost,
    /// The direct supertypes of each type a workspace file declares, and the
    /// names that link the file's declarations to other files.
    SubtypeEdges,
}

/// What a table's keys name, which decides who may share an entry.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Keying {
    /// [`content_key`]: the value follows from the file's text and language,
    /// so every file with that text shares it.
    Content,
    /// [`path_key`]: the value also depends on where the file is or what
    /// compiles it, so the same file of another worktree shares it.
    Path,
    /// A key of the table's own, which names no workspace file.
    Other,
}

impl Table {
    /// Every table, in the order the store opens them.
    pub const ALL: [Table; 11] = [
        Table::ItemTree,
        Table::DeclIndex,
        Table::WordIndex,
        Table::Trigrams,
        Table::Symbols,
        Table::DeclarationHash,
        Table::TypeIndex,
        Table::Stubs,
        Table::Usage,
        Table::BodyCost,
        Table::SubtypeEdges,
    ];

    /// The LMDB database name.
    pub fn name(self) -> &'static str {
        match self {
            Table::ItemTree => "item_tree",
            Table::DeclIndex => "decl_index",
            Table::WordIndex => "word_index",
            Table::Trigrams => "trigrams",
            Table::Symbols => "symbols",
            Table::DeclarationHash => "declaration_hash",
            Table::TypeIndex => "type_index",
            Table::Stubs => "stubs",
            Table::Usage => "usage",
            Table::BodyCost => "body_cost",
            Table::SubtypeEdges => "subtype_edges",
        }
    }

    /// Resolves a table from its LMDB database name.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "item_tree" => Some(Table::ItemTree),
            "decl_index" => Some(Table::DeclIndex),
            "word_index" => Some(Table::WordIndex),
            "trigrams" => Some(Table::Trigrams),
            "symbols" => Some(Table::Symbols),
            "declaration_hash" => Some(Table::DeclarationHash),
            "type_index" => Some(Table::TypeIndex),
            "stubs" => Some(Table::Stubs),
            "usage" => Some(Table::Usage),
            "body_cost" => Some(Table::BodyCost),
            "subtype_edges" => Some(Table::SubtypeEdges),
            _ => None,
        }
    }

    /// What this table's keys name.
    pub const fn keying(self) -> Keying {
        match self {
            Table::ItemTree | Table::WordIndex | Table::Trigrams | Table::DeclarationHash => {
                Keying::Content
            }
            Table::Symbols | Table::TypeIndex | Table::Usage | Table::SubtypeEdges => Keying::Path,
            Table::DeclIndex | Table::Stubs | Table::BodyCost => Keying::Other,
        }
    }

    /// Single-bit mask identifying this table within a `u16` table set.
    #[inline]
    pub const fn bit(self) -> u16 {
        1u16 << (self as usize)
    }

    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

/// A key for a [`Keying::Content`] table: the content hash, then the byte
/// that names how the text is read. It holds no path, so no entry depends on
/// the checkout it came from.
pub fn content_key(content_hash: &[u8; 16], language: u8) -> [u8; 17] {
    let mut key = [language; 17];
    key[..16].copy_from_slice(content_hash);
    key
}

/// A key for a [`Keying::Path`] table: the file's [`path_identity`], then its
/// content hash.
pub fn path_key(identity: &[u8; 16], content_hash: &[u8; 16]) -> [u8; 32] {
    let mut key = [0; 32];
    key[..16].copy_from_slice(identity);
    key[16..].copy_from_slice(content_hash);
    key
}

/// The identity of the file at `path`, relative to its worktree, as the
/// compilation `(module, name)` compiles it.
///
/// It is a digest, because LMDB bounds a key's length and a path has no such
/// bound. The lengths in it keep a module, a name and a path that contain
/// each other's separators apart.
pub fn path_identity(compilation: Option<(&str, &str)>, path: &str) -> [u8; 16] {
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    if let Some((module, name)) = compilation {
        for part in [module, name] {
            hasher.update(&(part.len() as u64).to_le_bytes());
            hasher.update(part.as_bytes());
        }
    }
    // The count tells a path without a compilation from one with it.
    hasher.update(&[if compilation.is_some() { 2 } else { 0 }]);
    hasher.update(path.as_bytes());
    hasher.digest128().to_be_bytes()
}

/// A key for an archive-keyed table: the archive's content hash, then a name
/// inside it.
pub fn archive_key(archive_hash: &[u8; 16], name: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(archive_hash.len() + name.len());
    key.extend_from_slice(archive_hash);
    key.extend_from_slice(name.as_bytes());
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two modules, names and paths that spell the same text when joined
    /// name different files.
    #[test]
    fn an_identity_keeps_its_parts_apart() {
        let path = "p/Shared.java";
        let identity = path_identity(Some(("app:main", "test")), path);
        assert_ne!(identity, path_identity(Some(("app", "main:test")), path));
        assert_ne!(identity, path_identity(Some(("app:maintest", "")), path));
        assert_ne!(identity, path_identity(None, path));
        assert_ne!(identity, path_identity(None, "app:maintestp/Shared.java"));
    }
}
