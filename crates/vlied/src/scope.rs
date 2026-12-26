// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What one check analyzes.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_vfs::FileLanguage;

/// The name every report gives source text read from standard input.
pub const STDIN_NAME: &str = "<stdin>";

/// The files a check analyzes.
#[derive(Copy, Clone, Debug)]
pub enum CheckScope<'a> {
    /// The workspace's working set.
    WorkingSet,
    /// One file, with the whole workspace indexed for it to resolve against.
    File(&'a Path),
    /// Source text that no file holds.
    Text(&'a TextInput),
}

/// Source text to check as a single in-memory file.
#[derive(Debug)]
pub struct TextInput {
    /// Where the text is checked: a path named [`STDIN_NAME`], which no
    /// source file has because it has no source extension.
    pub path: PathBuf,
    pub language: FileLanguage,
    pub content: Arc<str>,
    pub surroundings: Surroundings,
}

/// What source text is checked against, besides the JDK.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Surroundings {
    /// The sources and classpath of the workspace at the project directory.
    Workspace,
    /// Nothing: the project directory lies in no workspace, so its files
    /// aren't read.
    Alone,
}

/// Reads all of `reader` as UTF-8 source text, without a byte order mark.
///
/// # Errors
/// Returns the read's error, or [`std::io::ErrorKind::InvalidData`] for bytes
/// that aren't UTF-8.
pub fn read_source(mut reader: impl Read) -> std::io::Result<Arc<str>> {
    let mut text = String::new();
    reader.read_to_string(&mut text)?;
    Ok(Arc::from(text.strip_prefix('\u{feff}').unwrap_or(&text)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_is_read_without_its_byte_order_mark() {
        let read = read_source(&b"\xEF\xBB\xBFclass A {}"[..]).expect("UTF-8");
        assert_eq!(&*read, "class A {}");
    }

    #[test]
    fn source_that_is_not_utf8_is_refused() {
        let error = read_source(&b"class \xFF"[..]).expect_err("not UTF-8");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }
}
