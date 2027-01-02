// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LMDB data-format-1 validation for a short page-aligned data file. The
//! last allocated page in MDB_meta can be beyond EOF when the freeDB lists
//! the final pages. Prove that all absent pages are free using positional
//! reads of that tree, never the potentially damaged mapping.

use std::fs::File;
use std::mem::size_of;

use rustc_hash::FxHashSet;

// Native-endian, native-word disk layout: MDB_page, MDB_node, MDB_db,
// and MDB_meta in LMDB's mdb.c (MDB_DATA_VERSION = 1).
const WORD: usize = size_of::<usize>();
const PAGE_HEADER: usize = WORD + 8;
const NODE_HEADER: usize = 8;
const DB_HEADER: usize = 8 + 5 * WORD;
const FREE_DB: usize = PAGE_HEADER + 8 + 2 * WORD;
const LAST_PAGE: usize = FREE_DB + 2 * DB_HEADER;
const META_SIZE: usize = LAST_PAGE + 2 * WORD;
const BRANCH: u16 = 0x01;
const LEAF: u16 = 0x02;
const OVERFLOW: u16 = 0x04;
const META: u16 = 0x08;
const BIG_DATA: u16 = 0x01;
const MAX_DEPTH: u16 = 32; // LMDB CURSOR_STACK

fn word(bytes: &[u8], at: usize) -> Option<usize> {
    Some(usize::from_ne_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(*bytes.get(at..)?.first_chunk()?))
}

#[cfg(unix)]
fn read_at(file: &File, offset: usize, bytes: &mut [u8]) -> Option<()> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(bytes, offset as u64).ok()
}

#[cfg(windows)]
fn read_at(file: &File, offset: usize, mut bytes: &mut [u8]) -> Option<()> {
    use std::os::windows::fs::FileExt;
    let mut offset = offset as u64;
    while !bytes.is_empty() {
        let count = file.seek_read(bytes, offset).ok()?;
        if count == 0 {
            return None;
        }
        offset = offset.checked_add(count as u64)?;
        bytes = bytes.get_mut(count..)?;
    }
    Some(())
}

/// The exact commit and physical file length that a proof validates.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) struct Extent {
    pub id: usize,
    pub last_page: usize,
    pub bytes: usize,
}

/// Verify the missing pages are all present exactly once in the free list.
/// The caller checks that the committed epoch stayed the same during this
/// proof. Every file read is bounded by the sampled physical extent.
pub(super) fn all_absent_pages_free(file: &File, page_size: usize, extent: Extent) -> bool {
    if !(META_SIZE..=32_768).contains(&page_size)
        || !page_size.is_power_of_two()
        || !extent.bytes.is_multiple_of(page_size)
    {
        return false;
    }
    let first_missing = extent.bytes / page_size;
    let Some(missing) = extent
        .last_page
        .checked_sub(first_missing)
        .and_then(|n| n.checked_add(1))
    else {
        return false;
    };
    // Each omitted page requires at least one ID word physically on disk.
    if first_missing < 2 || missing > extent.bytes / WORD {
        return false;
    }
    let mut tree = FreeTree {
        file,
        page_size,
        extent,
        first_missing,
        visited: FxHashSet::default(),
        free: FxHashSet::default(),
        transactions: FxHashSet::default(),
        overflow_pages: 0,
    };
    tree.prove(missing).is_some()
}

struct FreeTree<'a> {
    file: &'a File,
    page_size: usize,
    extent: Extent,
    first_missing: usize,
    visited: FxHashSet<usize>,
    free: FxHashSet<usize>,
    transactions: FxHashSet<usize>,
    overflow_pages: usize,
}

struct FreeDb {
    root: usize,
    depth: u16,
    branch_pages: usize,
    leaf_pages: usize,
    overflow_pages: usize,
    entries: usize,
    main_root: usize,
}

impl FreeTree<'_> {
    fn page(&self, number: usize) -> Option<Vec<u8>> {
        if number >= self.first_missing {
            return None;
        }
        let mut bytes = vec![0; self.page_size];
        read_at(self.file, number.checked_mul(self.page_size)?, &mut bytes)?;
        (word(&bytes, 0)? == number).then_some(bytes)
    }

    fn root(&self) -> Option<FreeDb> {
        let meta = self.page(self.extent.id % 2)?;
        if u16_at(&meta, WORD + 2)? != META
            || u32_at(&meta, PAGE_HEADER)? != 0xBEEF_C0DE
            || u32_at(&meta, PAGE_HEADER + 4)? != 1
            || u32_at(&meta, FREE_DB)? as usize != self.page_size
            || word(&meta, LAST_PAGE)? != self.extent.last_page
            || word(&meta, LAST_PAGE + WORD)? != self.extent.id
        {
            return None;
        }
        // The root of the main database is live, not a freeDB page. A
        // short file cannot omit it, and an empty database uses P_INVALID.
        let main_root = word(&meta, FREE_DB + DB_HEADER + 8 + 4 * WORD)?;
        if main_root != usize::MAX && !(2..self.first_missing).contains(&main_root) {
            return None;
        }
        let db = FreeDb {
            depth: u16_at(&meta, FREE_DB + 6)?,
            branch_pages: word(&meta, FREE_DB + 8)?,
            leaf_pages: word(&meta, FREE_DB + 8 + WORD)?,
            overflow_pages: word(&meta, FREE_DB + 8 + 2 * WORD)?,
            entries: word(&meta, FREE_DB + 8 + 3 * WORD)?,
            root: word(&meta, FREE_DB + 8 + 4 * WORD)?,
            main_root,
        };
        let total_pages = db
            .branch_pages
            .checked_add(db.leaf_pages)?
            .checked_add(db.overflow_pages)?;
        ((1..=MAX_DEPTH).contains(&db.depth) && total_pages <= self.first_missing - 2).then_some(db)
    }

    fn visit(&mut self, number: usize) -> Option<()> {
        (number >= 2 && number < self.first_missing && self.visited.insert(number)).then_some(())
    }

    fn prove(&mut self, count: usize) -> Option<()> {
        let db = self.root()?;
        let mut pending = vec![(db.root, db.depth)];
        let mut branch_pages = 0;
        let mut leaf_pages = 0;
        self.visit(db.root)?;
        while let Some((number, depth)) = pending.pop() {
            let bytes = self.page(number)?;
            let flag = u16_at(&bytes, WORD + 2)?;
            if depth == 1 {
                if flag != LEAF {
                    return None;
                }
                leaf_pages += 1;
            } else {
                if flag != BRANCH {
                    return None;
                }
                branch_pages += 1;
            }
            for (index, node) in nodes(&bytes)?.into_iter().enumerate() {
                let size = usize::from(u16_at(node, 6)?);
                let data_at = NODE_HEADER.checked_add(size)?;
                node.get(..data_at)?;
                if depth == 1 {
                    self.leaf(node, data_at)?;
                } else {
                    let expected_size = if index == 0 { 0 } else { WORD };
                    if size != expected_size {
                        return None;
                    }
                    // Branch nodes store the low 32 bits and, on 64-bit
                    // builds, the next 16 bits of the child page number.
                    let high = if WORD > 4 {
                        usize::try_from(u64::from(u16_at(node, 4)?) << 32).ok()?
                    } else {
                        0
                    };
                    let child = high | u32_at(node, 0)? as usize;
                    self.visit(child)?;
                    pending.push((child, depth - 1));
                }
            }
        }
        let missing = self
            .free
            .iter()
            .filter(|&&id| id >= self.first_missing)
            .count();
        (branch_pages == db.branch_pages
            && leaf_pages == db.leaf_pages
            && self.overflow_pages == db.overflow_pages
            && self.transactions.len() == db.entries
            && self.visited.is_disjoint(&self.free)
            && !self.free.contains(&db.main_root)
            && !self.visited.contains(&db.main_root)
            && missing == count)
            .then_some(())
    }

    fn leaf(&mut self, node: &[u8], data_at: usize) -> Option<()> {
        let size = u32_at(node, 0)? as usize;
        let transaction = word(node, NODE_HEADER)?;
        if data_at != NODE_HEADER + WORD
            || transaction == 0
            || transaction > self.extent.id
            || !self.transactions.insert(transaction)
        {
            return None;
        }
        match u16_at(node, 4)? {
            0 => {
                let data = node.get(data_at..)?.get(..size)?;
                self.read_ids(data.len(), |at, bytes| {
                    bytes.copy_from_slice(data.get(at..)?.get(..bytes.len())?);
                    Some(())
                })
            }
            BIG_DATA => self.overflow(word(node, data_at)?, size),
            _ => None,
        }
    }

    fn overflow(&mut self, number: usize, size: usize) -> Option<()> {
        let first = self.page(number)?;
        if u16_at(&first, WORD + 2)? != OVERFLOW {
            return None;
        }
        let pages = u32_at(&first, WORD + 4)? as usize;
        let end = number.checked_add(pages)?;
        if pages == 0
            || end > self.first_missing
            || size.checked_add(PAGE_HEADER)? > pages.checked_mul(self.page_size)?
        {
            return None;
        }
        for page in number..end {
            self.visit(page)?;
        }
        self.overflow_pages = self.overflow_pages.checked_add(pages)?;
        let start = number
            .checked_mul(self.page_size)?
            .checked_add(PAGE_HEADER)?;
        let file = self.file;
        self.read_ids(size, |at, bytes| {
            read_at(file, start.checked_add(at)?, bytes)
        })
    }

    /// FreeDB values are native-word ID lists, starting with their count
    /// followed by page numbers in descending order. Read overflow records
    /// in page-sized pieces instead of allocating their claimed length.
    fn read_ids(
        &mut self,
        size: usize,
        mut read: impl FnMut(usize, &mut [u8]) -> Option<()>,
    ) -> Option<()> {
        if size < WORD || !size.is_multiple_of(WORD) {
            return None;
        }
        let mut count_bytes = [0; WORD];
        read(0, &mut count_bytes)?;
        let count = usize::from_ne_bytes(count_bytes);
        let end = count.checked_add(1)?.checked_mul(WORD)?;
        if end > size {
            return None;
        }
        let mut buffer = vec![0; self.page_size.min(end - WORD)];
        let mut at = WORD;
        let mut previous = None;
        while at < end {
            let len = buffer.len().min(end - at);
            let bytes = buffer.get_mut(..len)?;
            read(at, bytes)?;
            let (ids, []) = bytes.as_chunks::<WORD>() else {
                return None;
            };
            for &id in ids {
                let page = usize::from_ne_bytes(id);
                if page < 2 || page > self.extent.last_page || previous.is_some_and(|p| page >= p) {
                    return None;
                }
                previous = Some(page);
                if !self.free.insert(page) {
                    return None;
                }
            }
            at += len;
        }
        Some(())
    }
}

/// Node offsets occupy the lower part of a freeDB page and point into its
/// upper, packed-record area. Validate each offset before interpreting it.
fn nodes(bytes: &[u8]) -> Option<Vec<&[u8]>> {
    let lower = usize::from(u16_at(bytes, WORD + 4)?);
    let upper = usize::from(u16_at(bytes, WORD + 6)?);
    if lower < PAGE_HEADER || lower > upper || upper > bytes.len() || !lower.is_multiple_of(2) {
        return None;
    }
    let (offset_words, []) = bytes.get(PAGE_HEADER..lower)?.as_chunks::<2>() else {
        return None;
    };
    let offsets: Vec<usize> = offset_words
        .iter()
        .map(|&offset| usize::from(u16::from_ne_bytes(offset)))
        .collect();
    let mut bounds = offsets.clone();
    bounds.sort_unstable();
    if bounds.first().copied()? != upper || bounds.windows(2).any(|p| p[0] == p[1]) {
        return None;
    }
    bounds.push(bytes.len());
    offsets
        .into_iter()
        .map(|start| {
            let index = bounds.binary_search(&start).ok()?;
            let end = *bounds.get(index + 1)?;
            let node = bytes.get(start..end)?;
            (start.is_multiple_of(2) && node.len() >= NODE_HEADER).then_some(node)
        })
        .collect()
}
