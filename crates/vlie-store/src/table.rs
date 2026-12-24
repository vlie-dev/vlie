// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The store's tables and the key layouts callers build for them.

/// One database of the store.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Table {
    /// Each workspace file's item tree, keyed by path and content hash.
    ItemTree,
    /// One class index per archive content hash and optional target release.
    DeclIndex,
    /// Each file's word filter, for find references (ADR-0452).
    WordIndex,
    /// Each workspace file's trigram set, for text search (ADR-0452).
    Trigrams,
    /// Each workspace file's outline symbols, for the declaration index
    /// (ADR-0452).
    Symbols,
    /// Each workspace file's declaration hash, for the workspace declaration
    /// fingerprint (ADR-0452).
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

    /// Single-bit mask identifying this table within a `u16` table set.
    #[inline]
    pub const fn bit(self) -> u16 {
        1u16 << (self as usize)
    }

    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

/// A key for a file-keyed table: the file's identity, then its content hash.
///
/// The identity comes first, so every entry of one file shares a prefix and
/// a changed file's old entries are found by [`Writer::delete_prefix`].
///
/// [`Writer::delete_prefix`]: crate::Writer::delete_prefix
pub fn file_key(identity: &str, content_hash: &[u8; 16]) -> Vec<u8> {
    let mut key = Vec::with_capacity(identity.len() + 1 + content_hash.len());
    key.extend_from_slice(identity.as_bytes());
    key.push(0);
    key.extend_from_slice(content_hash);
    key
}

/// The prefix every key of `identity` starts with.
pub fn file_key_prefix(identity: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(identity.len() + 1);
    key.extend_from_slice(identity.as_bytes());
    key.push(0);
    key
}

/// A key for an archive-keyed table: the archive's content hash, then a name
/// inside it.
pub fn archive_key(archive_hash: &[u8; 16], name: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(archive_hash.len() + name.len());
    key.extend_from_slice(archive_hash);
    key.extend_from_slice(name.as_bytes());
    key
}
