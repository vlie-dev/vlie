// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Real archives and the edits a property test makes to their contents.

use std::io::{Cursor, Read as _, Write as _};
use std::path::{Path, PathBuf};

use proptest::prelude::*;
use proptest::sample::Index;

/// The path of the fixture `name`.
pub(crate) fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The name and the bytes of each entry of the archive at `path` whose name
/// ends in `suffix`, in the archive's order. An archive with none fails the
/// test, which would otherwise try nothing.
pub(crate) fn archive_entries(path: &Path, suffix: &str) -> Vec<(String, Vec<u8>)> {
    let mut archive = vlie_binary_archives::open_archive(path).expect("open the archive");
    let mut entries = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).expect("read an entry");
        let name = entry.name().expect("an entry has a name").into_owned();
        if name.ends_with(suffix) {
            let mut bytes = Vec::new();
            entry
                .read_to_end(&mut bytes)
                .expect("read the entry's bytes");
            entries.push((name, bytes));
        }
    }
    assert!(!entries.is_empty(), "{} has no {suffix}", path.display());
    entries
}

/// An archive that stores `entries` as they are.
pub(crate) fn stored(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in entries {
        archive.start_file(*name, options).expect("start an entry");
        archive.write_all(bytes).expect("write the entry's bytes");
    }
    archive.finish().expect("finish the archive").into_inner()
}

/// One change to a file's bytes. A place is relative to the file's length.
#[derive(Clone, Debug)]
pub(crate) enum Edit {
    /// Put this byte at the place.
    Set(Index, u8),
    /// Put these two bytes, a count or an index, at the place.
    SetTwo(Index, [u8; 2]),
    /// End the file at the place.
    Truncate(Index),
    /// Remove up to this many bytes from the place.
    Remove(Index, usize),
    /// Write up to this many bytes from the first place again at the second,
    /// this many times.
    Repeat(Index, usize, Index, usize),
}

/// A few edits, most of them small, so what is left still reads far in.
pub(crate) fn edits() -> impl Strategy<Value = Vec<Edit>> {
    const EDGES: &[[u8; 2]] = &[[0, 0], [0, 1], [0x7F, 0xFF], [0x80, 0], [0xFF, 0xFF]];
    let edit = prop_oneof![
        8 => (any::<Index>(), any::<u8>()).prop_map(|(at, byte)| Edit::Set(at, byte)),
        4 => (any::<Index>(), prop::sample::select(EDGES))
            .prop_map(|(at, bytes)| Edit::SetTwo(at, bytes)),
        1 => any::<Index>().prop_map(Edit::Truncate),
        2 => (any::<Index>(), 1usize..16).prop_map(|(at, len)| Edit::Remove(at, len)),
        2 => (any::<Index>(), 1usize..16, any::<Index>(), 1usize..400)
            .prop_map(|(from, len, to, times)| Edit::Repeat(from, len, to, times)),
    ];
    prop::collection::vec(edit, 1..6)
}

/// `bytes` with `edits` made in order.
pub(crate) fn apply(bytes: &[u8], edits: &[Edit]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    for edit in edits {
        let len = out.len();
        if len == 0 {
            break;
        }
        match edit {
            Edit::Set(at, byte) => out[at.index(len)] = *byte,
            Edit::SetTwo(at, bytes) => {
                let at = at.index(len);
                let end = len.min(at + 2);
                out[at..end].copy_from_slice(&bytes[..end - at]);
            }
            Edit::Truncate(at) => out.truncate(at.index(len)),
            Edit::Remove(at, count) => {
                let at = at.index(len);
                out.drain(at..len.min(at + count));
            }
            Edit::Repeat(from, count, to, times) => {
                let from = from.index(len);
                let unit = out[from..len.min(from + count)].repeat(*times);
                let to = to.index(len);
                out.splice(to..to, unit);
            }
        }
    }
    out
}
