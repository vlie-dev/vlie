// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Refactoring transactions (SPC-0350, ADR-0454): the one form every edit
//! the server proposes takes.
//!
//! A producer, such as rename, a fix or completion's import, builds a
//! [`RefactoringTransaction`] against the text it read, and [`validate`]
//! checks it against the current text before it is sent: its edits don't
//! overlap, no file changed since the edits were computed, and no file the
//! edits leave has a syntax error it didn't have. A transaction is sent
//! whole or refused, never in part (REQ-9919).
//!
//! The transaction names files by `FileId` and holds no Salsa value, so it
//! crosses threads and outlives the revision it was built on.
//!
//! [`validate`]: RefactoringTransaction::validate

use std::path::{Component, Path, PathBuf};

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{ContentHash, FileId, Language};
use vlie_parser::{ParseMode, SyntaxNode};
use vlie_salsa::Db;

/// One replacement of the text at `range`, in the file's text as it was
/// when the edit was computed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    /// The range replaced.
    pub range: TextRange,
    /// The text that replaces it.
    pub new_text: SmolStr,
}

impl TextEdit {
    /// Insertions may touch a replacement at either end, but two at one point have no order.
    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        let (a, b) = (self.range, other.range);
        a == b || (a.start() < b.end() && b.start() < a.end())
    }
}

/// The edits of one file, and the hash of the text they were computed on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEdit {
    /// The file.
    pub file: FileId,
    /// The hash of the text the edits' ranges are in.
    pub content_hash: ContentHash,
    /// The edits, in the order they were added; [`RefactoringTransaction::validate`]
    /// sorts them.
    pub edits: Vec<TextEdit>,
}

/// A whole edit: every change to the workspace one action makes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RefactoringTransaction {
    /// What the edit does, as the editor may show it.
    pub label: SmolStr,
    /// The text edits, one entry per file.
    pub file_edits: Vec<FileEdit>,
    /// The files to create, by path, with their text.
    pub creates: Vec<(String, String)>,
    /// The files to delete.
    pub deletes: Vec<FileId>,
    /// The files to move, each with its new file name in the same
    /// directory, as a class rename moves its file.
    pub moves: Vec<(FileId, String)>,
}

/// Why a transaction can't be sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransactionError {
    /// The transaction names a file the workspace doesn't have.
    MissingFile(FileId),
    /// Two edits of one file overlap.
    Overlap {
        /// The file.
        file: FileId,
        /// The first edit's range.
        first: TextRange,
        /// The overlapping edit's range.
        second: TextRange,
    },
    /// The file changed since the edits were computed.
    StaleContent(FileId),
    /// The edits leave the file with a syntax error it didn't have.
    BreaksSyntax(FileId),
    /// A target is malformed, collides, or would create invalid source.
    InvalidTarget(String),
}

impl std::fmt::Display for TransactionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransactionError::MissingFile(_) => f.write_str("a file the edit needs is gone"),
            TransactionError::InvalidTarget(path) => write!(f, "invalid edit target {path}"),
            TransactionError::Overlap { .. } => f.write_str("the edit's changes overlap"),
            TransactionError::StaleContent(_) => {
                f.write_str("a file changed since the edit was computed")
            }
            TransactionError::BreaksSyntax(_) => {
                f.write_str("the edit would leave a file that doesn't parse")
            }
        }
    }
}

impl std::error::Error for TransactionError {}

impl RefactoringTransaction {
    /// An empty transaction titled `label`.
    pub fn new(label: impl Into<SmolStr>) -> Self {
        RefactoringTransaction {
            label: label.into(),
            ..Self::default()
        }
    }

    /// Replace `range` of `file` with `new_text`. The file's current text is
    /// the one the range is in.
    pub fn edit(
        &mut self,
        db: &dyn Db,
        file: FileId,
        range: TextRange,
        new_text: impl Into<SmolStr>,
    ) -> Result<(), TransactionError> {
        let edits = self.file_edits_of(db, file)?;
        edits.push(TextEdit {
            range,
            new_text: new_text.into(),
        });
        Ok(())
    }

    /// Insert `text` at `offset` of `file`.
    pub fn insert(
        &mut self,
        db: &dyn Db,
        file: FileId,
        offset: TextSize,
        text: impl Into<SmolStr>,
    ) -> Result<(), TransactionError> {
        self.edit(db, file, TextRange::empty(offset), text)
    }

    /// Replace `node` of `file` with `new_text`.
    pub fn replace_node(
        &mut self,
        db: &dyn Db,
        file: FileId,
        node: &SyntaxNode,
        new_text: impl Into<SmolStr>,
    ) -> Result<(), TransactionError> {
        self.edit(db, file, node.text_range(), new_text)
    }

    /// Delete `node` of `file`.
    pub fn delete_node(
        &mut self,
        db: &dyn Db,
        file: FileId,
        node: &SyntaxNode,
    ) -> Result<(), TransactionError> {
        self.edit(db, file, node.text_range(), "")
    }

    /// Move `file` to `new_name` in its directory.
    pub fn move_file(&mut self, file: FileId, new_name: impl Into<String>) {
        self.moves.push((file, new_name.into()));
    }

    /// Whether the transaction changes nothing.
    pub fn is_empty(&self) -> bool {
        self.file_edits.iter().all(|f| f.edits.is_empty())
            && self.creates.is_empty()
            && self.deletes.is_empty()
            && self.moves.is_empty()
    }

    /// The edits of `file`, adding its entry, stamped with the hash of its
    /// current text, the first time.
    fn file_edits_of(
        &mut self,
        db: &dyn Db,
        file: FileId,
    ) -> Result<&mut Vec<TextEdit>, TransactionError> {
        if let Some(index) = self.file_edits.iter().position(|f| f.file == file) {
            return Ok(&mut self.file_edits[index].edits);
        }
        let source = db
            .lookup_file(file)
            .ok_or(TransactionError::MissingFile(file))?;
        self.file_edits.push(FileEdit {
            file,
            content_hash: ContentHash::of(source.content(db)),
            edits: Vec::new(),
        });
        Ok(&mut self.file_edits.last_mut().expect("just pushed").edits)
    }

    /// Check the transaction against the current text and put each file's
    /// edits in order (REQ-9919): it is refused for a missing file, two
    /// overlapping edits, a file whose text changed since the edits were
    /// computed, or edits that leave a file with more syntax errors than it
    /// had.
    pub fn validate(mut self, db: &dyn Db) -> Result<Self, TransactionError> {
        for file_edit in &mut self.file_edits {
            let file = file_edit.file;
            let source = db
                .lookup_file(file)
                .ok_or(TransactionError::MissingFile(file))?;
            let text = source.content(db);
            if ContentHash::of(text) != file_edit.content_hash {
                return Err(TransactionError::StaleContent(file));
            }
            file_edit
                .edits
                .sort_by_key(|e| (e.range.start(), e.range.end()));
            file_edit.edits.dedup();
            for pair in file_edit.edits.windows(2) {
                let (first, second) = (pair[0].range, pair[1].range);
                if pair[0].overlaps(&pair[1]) {
                    return Err(TransactionError::Overlap {
                        file,
                        first,
                        second,
                    });
                }
            }
            let patched = checked_apply(text, &file_edit.edits)
                .ok_or(TransactionError::StaleContent(file))?;
            let language = source.language(db);
            if syntax_errors(source.path(db), &patched, language)
                > vlie_parser::queries::full_cst(db, source).errors.len()
            {
                return Err(TransactionError::BreaksSyntax(file));
            }
        }
        for &file in &self.deletes {
            if db.lookup_file(file).is_none() {
                return Err(TransactionError::MissingFile(file));
            }
        }
        if !self.moves.is_empty() || !self.creates.is_empty() {
            self.validate_targets(db)?;
        }
        Ok(self)
    }

    fn validate_targets(&self, db: &dyn Db) -> Result<(), TransactionError> {
        let mut occupied = FxHashSet::default();
        if let Some(workspace) = db.workspace() {
            for &file in workspace.files(db).iter() {
                if let Some(source) = db.lookup_file(file) {
                    occupied.insert(PathBuf::from(source.path(db).as_str()));
                }
            }
        }
        let mut reserve = |target: &Path| {
            if !occupied.insert(target.to_owned()) {
                return Err(TransactionError::InvalidTarget(
                    target.display().to_string(),
                ));
            }
            Ok(())
        };
        for (path, text) in &self.creates {
            let target = Path::new(path);
            let language = target
                .extension()
                .and_then(|ext| ext.to_str())
                .map(Language::from_extension);
            if target.file_name().is_none()
                || path.contains('\0')
                || path.ends_with(['/', '\\'])
                || path.split(['/', '\\']).any(|s| matches!(s, "." | ".."))
                || language.is_none_or(|lang| {
                    !matches!(
                        lang,
                        Language::Java | Language::Kotlin | Language::KotlinScript
                    ) || syntax_errors(path, text, lang) > 0
                })
            {
                return Err(TransactionError::InvalidTarget(path.clone()));
            }
            reserve(target)?;
        }
        let mut moved = FxHashSet::default();
        for (file, name) in &self.moves {
            let source = db
                .lookup_file(*file)
                .ok_or(TransactionError::MissingFile(*file))?;
            let path = Path::new(source.path(db).as_str());
            let target = Path::new(name);
            if !matches!(target.components().next(), Some(Component::Normal(_)))
                || name.contains(['/', '\\', '\0', ':'])
                || target.extension().is_none()
                || path.extension() != target.extension()
                || path.file_name() == target.file_name()
                || !moved.insert(*file)
                || self.deletes.contains(file)
            {
                return Err(TransactionError::InvalidTarget(name.clone()));
            }
            reserve(&path.with_file_name(name))?;
        }
        Ok(())
    }
}

/// `text` with `edits`, sorted and non-overlapping, applied.
pub fn apply(text: &str, edits: &[TextEdit]) -> String {
    checked_apply(text, edits).unwrap_or_else(|| text.to_owned())
}

fn checked_apply(text: &str, edits: &[TextEdit]) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for edit in edits {
        let start = usize::from(edit.range.start());
        let end = usize::from(edit.range.end());
        if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            return None;
        }
        out.push_str(text.get(from..start)?);
        out.push_str(&edit.new_text);
        from = end;
    }
    out.push_str(text.get(from..)?);
    Some(out)
}

/// The parse errors of `text` as the file at `path` holds it, read as the
/// parse queries read it: a `module-info.java` by the module grammar.
fn syntax_errors(path: &str, text: &str, language: Language) -> usize {
    match language {
        Language::Java => vlie_parser::parse_java_at(path, text, ParseMode::Full)
            .errors()
            .len(),
        Language::Kotlin | Language::KotlinScript => {
            vlie_parser::parse_kotlin(text, ParseMode::Full)
                .errors()
                .len()
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    #[test]
    fn split_utf8_offsets_refuse_the_whole_transaction() {
        let text = "class Ω {}";
        let mut db = TestDb::new();
        let (_, id) = db.add_java(text);
        for (start, end) in [(7u32, 7u32), (6, 7), (7, 8)] {
            let mut tx = RefactoringTransaction::new("rename");
            tx.edit(db.db(), id, TextRange::new(start.into(), end.into()), "A")
                .unwrap();
            assert_eq!(apply(text, &tx.file_edits[0].edits), text);
            assert_eq!(
                tx.validate(db.db()),
                Err(TransactionError::StaleContent(id))
            );
        }
    }

    #[test]
    fn resource_operations_share_a_target_namespace() {
        let mut db = TestDb::new();
        let (_, id) = db.add_file_at("src/A.java", "class A {}", Language::Java);
        db.add_file_at("src/B.java", "class B {}", Language::Java);
        db.seal_workspace();
        for name in ["B.java", "../C.java", r"..\C.java", "C.kt", ""] {
            let mut tx = RefactoringTransaction::new("move");
            tx.move_file(id, name);
            assert!(
                matches!(
                    tx.validate(db.db()),
                    Err(TransactionError::InvalidTarget(_))
                ),
                "{name}"
            );
        }
        for (path, text) in [
            ("src/C.java", "class C {"),
            ("src/B.java", ""),
            ("../C.kt", ""),
        ] {
            let mut tx = RefactoringTransaction::new("create");
            tx.creates.push((path.into(), text.into()));
            assert!(
                matches!(
                    tx.validate(db.db()),
                    Err(TransactionError::InvalidTarget(_))
                ),
                "{path}"
            );
        }
        let mut tx = RefactoringTransaction::new("both");
        tx.creates.push(("src/C.java".into(), "class C {}".into()));
        assert!(tx.clone().validate(db.db()).is_ok());
        tx.move_file(id, "C.java");
        assert!(matches!(
            tx.validate(db.db()),
            Err(TransactionError::InvalidTarget(_))
        ));
    }

    fn range(text: &str, needle: &str) -> TextRange {
        let start = text.find(needle).unwrap();
        TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
    }

    /// REQ-9919: a transaction whose edits are sound validates, sorted, and
    /// applies to the text it was built on.
    #[test]
    fn a_sound_transaction_validates_and_applies() {
        let text = "class A { int a; int b; }";
        let mut db = TestDb::new();
        let (_, id) = db.add_java(text);
        let mut tx = RefactoringTransaction::new("rename");
        tx.edit(db.db(), id, range(text, "b;"), "y;").unwrap();
        tx.edit(db.db(), id, range(text, "a;"), "x;").unwrap();
        let tx = tx.validate(db.db()).unwrap();
        assert_eq!(
            apply(text, &tx.file_edits[0].edits),
            "class A { int x; int y; }"
        );
    }

    /// REQ-9919: overlapping edits are refused.
    #[test]
    fn overlapping_edits_are_refused() {
        let text = "class A { int value; }";
        let mut db = TestDb::new();
        let (_, id) = db.add_java(text);
        let mut tx = RefactoringTransaction::new("bad");
        tx.edit(db.db(), id, range(text, "int value"), "long value")
            .unwrap();
        tx.edit(db.db(), id, range(text, "value"), "count").unwrap();
        assert!(matches!(
            tx.validate(db.db()),
            Err(TransactionError::Overlap { .. })
        ));
    }

    /// REQ-9919: a file that changed since the edit was computed is refused.
    #[test]
    fn a_changed_file_is_refused() {
        let text = "class A { int a; }";
        let mut db = TestDb::new();
        let (source, id) = db.add_java(text);
        let mut tx = RefactoringTransaction::new("stale");
        tx.edit(db.db(), id, range(text, "a;"), "b;").unwrap();
        db.set_file_text(source, "class A { int a; int c; }");
        assert_eq!(
            tx.validate(db.db()),
            Err(TransactionError::StaleContent(id))
        );
    }

    /// REQ-9919: an edit that breaks the parse is refused, in Java and in
    /// Kotlin.
    #[test]
    fn an_edit_that_breaks_the_syntax_is_refused() {
        let java = "class A { int a; }";
        let kotlin = "class A { val a = 1 }";
        let mut db = TestDb::new();
        let (_, java_id) = db.add_java(java);
        let (_, kotlin_id) = db.add_kotlin(kotlin);
        let mut tx = RefactoringTransaction::new("java");
        tx.edit(db.db(), java_id, range(java, "a;"), "a").unwrap();
        assert_eq!(
            tx.validate(db.db()),
            Err(TransactionError::BreaksSyntax(java_id))
        );
        let mut tx = RefactoringTransaction::new("kotlin");
        tx.edit(db.db(), kotlin_id, range(kotlin, "= 1"), "= (")
            .unwrap();
        assert_eq!(
            tx.validate(db.db()),
            Err(TransactionError::BreaksSyntax(kotlin_id))
        );
    }

    /// REQ-9919: a transaction naming a file the workspace lacks is refused.
    #[test]
    fn a_missing_file_is_refused() {
        let db = TestDb::new();
        let mut tx = RefactoringTransaction::new("gone");
        assert_eq!(
            tx.edit(db.db(), FileId::new(77), TextRange::default(), "x"),
            Err(TransactionError::MissingFile(FileId::new(77)))
        );
    }
}
