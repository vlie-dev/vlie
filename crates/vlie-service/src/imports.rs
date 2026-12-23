// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A file's import block as data, and every edit to it.
//!
//! Completion's import, the add-import and remove-import fixes, organize
//! imports and fix-all all edit imports through [`ImportBlock`], so an
//! import is added, removed and ordered one way in Java and Kotlin. The
//! block has one order: a Java file's module imports, then its single-type
//! and on-demand imports, then its static imports, each group in path order
//! and the groups apart by a blank line; a Kotlin file's imports in path
//! order (REQ-9934, REQ-1351). The file's `static_imports` and
//! `alias_imports` format settings choose where its static imports and
//! aliased imports sit (REQ-3313).

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Language, SyntaxKind};
pub use vlie_formatter::imports::ImportKind as ImportGroup;
use vlie_formatter::imports::{ImportKey, ImportLayout};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};

use crate::transaction::{RefactoringTransaction, TransactionError};

/// One import declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    /// The group it sorts in.
    pub group: ImportGroup,
    /// The dotted path as written, ending in `.*` when it's on demand; a
    /// module import's module name.
    pub path: SmolStr,
    /// A Kotlin `as` alias.
    pub alias: Option<SmolStr>,
    /// The path's text, from its first segment to its `*` or last segment.
    pub path_range: TextRange,
    /// The declaration, from `import` to its last token.
    pub statement: TextRange,
    /// The declaration's whole line with its line break, when nothing else
    /// is on the line, else the declaration alone: what removing it deletes.
    pub line: TextRange,
}

impl Import {
    fn key(&self) -> ImportKey<'_> {
        ImportKey {
            kind: self.group,
            path: self.path.as_str(),
            alias: self.alias.as_deref(),
        }
    }
}

/// A file's import block: its imports in source order, where an added
/// import goes when there are none, and whether a comment sits between two
/// imports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportBlock {
    language: Language,
    imports: Vec<Import>,
    commented: bool,
    /// The end of the package declaration, or of the header of a file
    /// with none.
    package_end: Option<TextSize>,
}

/// Where an added import goes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Anchor {
    Before(usize),
    After(usize),
    BeforeSection(usize),
    AfterSection(usize),
    /// Where the block was, when the same edit removes every import.
    InPlaceOf(usize),
    AfterPackage(TextSize),
    FileStart,
}

/// A single-type import cannot redeclare a top-level type (JLS 7.5.1).
pub(crate) fn declares_top_level(db: &dyn Db, file: SourceFile, name: &str) -> bool {
    vlie_def::queries::item_tree(db, file)
        .items
        .iter()
        .any(|item| match item {
            vlie_def::Item::Class(class) => class.name.as_ref().is_some_and(|n| n.as_str() == name),
            vlie_def::Item::TypeAlias(alias) => alias.name.as_str() == name,
            _ => false,
        })
}

impl ImportBlock {
    /// The single type import binding `name` to a different path, including a Kotlin alias.
    pub fn conflicting(&self, name: &str, fqn: &str) -> Option<&Import> {
        self.imports.iter().find(|import| {
            import.group == ImportGroup::Type
                && import.path != fqn
                && !import.path.ends_with(".*")
                && import
                    .alias
                    .as_deref()
                    .or_else(|| import.path.rsplit('.').next())
                    == Some(name)
        })
    }

    /// The import block of `file`, read from its syntax tree.
    pub fn of(db: &dyn Db, file: SourceFile) -> ImportBlock {
        let parse = vlie_parser::queries::full_cst(db, file);
        let root = SyntaxNode::new_root(parse.green().clone());
        ImportBlock::read(&root, file.content(db), file.language(db))
    }

    fn read(root: &SyntaxNode, text: &str, language: Language) -> ImportBlock {
        let mut imports = Vec::new();
        let mut package_end = None;
        for node in root.descendants() {
            match node.kind() {
                SyntaxKind::PACKAGE_DECL | SyntaxKind::KT_PACKAGE_DIRECTIVE => {
                    package_end = package_end
                        .or_else(|| significant(&node).last().map(|t| t.text_range().end()));
                }
                SyntaxKind::IMPORT_DECL
                | SyntaxKind::IMPORT_MODULE_DECL
                | SyntaxKind::KT_IMPORT_DIRECTIVE => {
                    if let Some(import) = read_import(&node, text) {
                        imports.push(import);
                    }
                }
                _ => {}
            }
        }
        // With no package declaration, an import goes after the header.
        let package_end = package_end.or_else(|| header_end(root, text));
        let commented = match (imports.first(), imports.last()) {
            (Some(first), Some(last)) => {
                comment_between(root, first.statement.end(), last.statement.start())
            }
            _ => false,
        };
        ImportBlock {
            language,
            imports,
            commented,
            package_end,
        }
    }

    /// The imports, in source order.
    pub fn imports(&self) -> &[Import] {
        &self.imports
    }

    /// The index of the import whose declaration `range` touches, as an
    /// unused-import diagnostic reports it.
    pub fn at(&self, range: TextRange) -> Option<usize> {
        self.imports.iter().position(|import| {
            import
                .statement
                .intersect(range)
                .is_some_and(|i| !i.is_empty())
                || import.statement.contains_range(range)
                || range.contains_range(import.statement)
        })
    }

    /// The one edit that removes the imports at the indices `remove`, each
    /// with its line, and adds a type import of each of `add` at its place
    /// in the order, keeping the text between the imports it doesn't touch;
    /// `None` when there's nothing to change.
    pub fn edit(
        &self,
        text: &str,
        remove: &[usize],
        add: &[SmolStr],
        layout: ImportLayout,
    ) -> Option<(TextRange, String)> {
        self.edit_repathing(text, remove, add, &[], layout)
    }

    /// [`ImportBlock::edit`], which also gives each import at an index of
    /// `repath` the path beside it, in place, keeping its `static`, its
    /// alias and its place, so the one edit carries every change to the
    /// block and no two overlap.
    pub fn edit_repathing(
        &self,
        text: &str,
        remove: &[usize],
        add: &[SmolStr],
        repath: &[(usize, SmolStr)],
        layout: ImportLayout,
    ) -> Option<(TextRange, String)> {
        let removed: FxHashSet<usize> = remove.iter().copied().collect();
        let kept: Vec<usize> = (0..self.imports.len())
            .filter(|i| !removed.contains(i))
            .collect();
        // A block that empties takes the blank line after it along, so the
        // header isn't left with two.
        let emptied = kept.is_empty() && add.is_empty();
        let last = self.imports.len().checked_sub(1);
        let mut ops: Vec<(TextRange, String)> = removed
            .iter()
            .filter_map(|&i| Some((i, self.imports.get(i)?)))
            .map(|(i, import)| {
                let mut line = import.line;
                let rest = &text[usize::from(line.end())..];
                let blank = ["\r\n", "\n"].into_iter().find(|nl| rest.starts_with(nl));
                if emptied
                    && Some(i) == last
                    && let Some(blank) = blank
                {
                    line = TextRange::new(line.start(), line.end() + TextSize::of(blank));
                }
                (line, String::new())
            })
            .collect();
        ops.extend(
            repath
                .iter()
                .filter(|(i, _)| !removed.contains(i))
                .filter_map(|(i, path)| Some((self.imports.get(*i)?.path_range, path.to_string()))),
        );
        let mut adds: Vec<_> = add
            .iter()
            .map(|path| ImportKey {
                kind: ImportGroup::Type,
                path: path.as_str(),
                alias: None,
            })
            .filter(|key| !kept.iter().any(|&i| self.imports[i].key() == *key))
            .collect();
        adds.sort_by(|a, b| layout.compare(self.language, *a, *b));
        adds.dedup();
        let mut pending: Option<(Anchor, Vec<String>)> = None;
        for key in adds {
            let anchor = self.anchor(&kept, key, layout);
            let statement = layout.format_statement(self.language, key);
            match &mut pending {
                Some((at, statements)) if *at == anchor => statements.push(statement),
                _ => {
                    if let Some((at, statements)) = pending.take() {
                        ops.push(self.insertion(text, at, &statements));
                    }
                    pending = Some((anchor, vec![statement]));
                }
            }
        }
        if let Some((at, statements)) = pending {
            ops.push(self.insertion(text, at, &statements));
        }
        splice(text, ops)
    }

    /// The edit that organizes the block: drops the imports at `remove` and
    /// the duplicates, and orders the rest, rewriting the block's lines and
    /// nothing else (REQ-9931). `None` when the block is organized already,
    /// or when a comment between two imports belongs to an import the block
    /// can't name, so moving it would lose the user's text.
    pub fn organize(
        &self,
        text: &str,
        remove: &[usize],
        layout: ImportLayout,
    ) -> Option<(TextRange, String)> {
        let (first, last) = (self.imports.first()?, self.imports.last()?);
        if self.commented {
            return None;
        }
        let mut seen = FxHashSet::default();
        let mut kept: Vec<&Import> = self
            .imports
            .iter()
            .enumerate()
            .filter(|(i, import)| !remove.contains(i) && seen.insert(import.key()))
            .map(|(_, import)| import)
            .collect();
        kept.sort_by(|a, b| layout.compare(self.language, a.key(), b.key()));
        let (range, organized) = if kept.is_empty() {
            (
                TextRange::new(first.line.start(), last.line.end()),
                String::new(),
            )
        } else {
            let indent = indent_of(text, first);
            let mut out = String::new();
            for (n, import) in kept.iter().enumerate() {
                if n > 0 {
                    let gap = if layout.same_section(self.language, kept[n - 1].key(), import.key())
                    {
                        "\n"
                    } else {
                        "\n\n"
                    };
                    out.push_str(gap);
                    out.push_str(indent);
                }
                out.push_str(text.get(std::ops::Range::<usize>::from(import.statement))?);
            }
            (
                TextRange::new(first.statement.start(), last.statement.end()),
                out,
            )
        };
        let current = text.get(std::ops::Range::<usize>::from(range))?;
        (current != organized).then_some((range, organized))
    }

    /// Insert within the matching section, or start a section at its sorted position.
    fn anchor(&self, kept: &[usize], key: ImportKey<'_>, layout: ImportLayout) -> Anchor {
        let mut last_in_section = None;
        let mut next_section = None;
        for &i in kept {
            let existing = self.imports[i].key();
            let follows = layout.compare(self.language, existing, key).is_gt();
            if layout.same_section(self.language, existing, key) {
                if follows {
                    return Anchor::Before(i);
                }
                last_in_section = Some(i);
            } else if follows && next_section.is_none() {
                next_section = Some(i);
            }
        }
        if let Some(i) = last_in_section {
            return Anchor::After(i);
        }
        if let Some(i) = next_section {
            return Anchor::BeforeSection(i);
        }
        if let Some(&i) = kept.last() {
            return Anchor::AfterSection(i);
        }
        if !self.imports.is_empty() {
            return Anchor::InPlaceOf(0);
        }
        match self.package_end {
            Some(end) => Anchor::AfterPackage(end),
            None => Anchor::FileStart,
        }
    }

    /// The insertion of `statements`, in order, at `anchor`.
    fn insertion(&self, text: &str, anchor: Anchor, statements: &[String]) -> (TextRange, String) {
        match anchor {
            Anchor::Before(i) => {
                let import = &self.imports[i];
                let indent = indent_of(text, import);
                let mut out = String::new();
                for statement in statements {
                    out.push_str(statement);
                    out.push('\n');
                    out.push_str(indent);
                }
                (TextRange::empty(import.statement.start()), out)
            }
            Anchor::After(i) => {
                let import = &self.imports[i];
                let indent = indent_of(text, import);
                let mut out = String::new();
                for statement in statements {
                    out.push('\n');
                    out.push_str(indent);
                    out.push_str(statement);
                }
                (TextRange::empty(import.statement.end()), out)
            }
            Anchor::BeforeSection(i) => {
                let import = &self.imports[i];
                let indent = indent_of(text, import);
                let joined = statements.join(&format!("\n{indent}"));
                (
                    TextRange::empty(import.statement.start()),
                    format!("{joined}\n\n{indent}"),
                )
            }
            Anchor::AfterSection(i) => {
                let import = &self.imports[i];
                let indent = indent_of(text, import);
                let joined = statements.join(&format!("\n{indent}"));
                (
                    TextRange::empty(import.statement.end()),
                    format!("\n\n{indent}{joined}"),
                )
            }
            Anchor::InPlaceOf(i) => {
                let import = &self.imports[i];
                let indent = indent_of(text, import);
                let mut out = String::new();
                for statement in statements {
                    out.push_str(indent);
                    out.push_str(statement);
                    out.push('\n');
                }
                (TextRange::empty(import.line.start()), out)
            }
            Anchor::AfterPackage(end) => (
                TextRange::empty(end),
                format!("\n\n{}", statements.join("\n")),
            ),
            Anchor::FileStart => (
                TextRange::empty(TextSize::from(0)),
                format!("{}\n\n", statements.join("\n")),
            ),
        }
    }
}

/// The transaction that imports `fqn` into `file` at its place in the
/// block's order, validated against its current text (ADR-0454), as
/// completion and the add-import fix send it, with the text laid out by
/// `options`.
pub fn import_transaction(
    db: &dyn Db,
    file: SourceFile,
    fqn: &str,
    options: &crate::formatting::FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let block = ImportBlock::of(db, file);
    let mut transaction = RefactoringTransaction::new(format!("Import '{fqn}'"));
    if let Some((range, text)) =
        block.edit(file.content(db), &[], &[SmolStr::new(fqn)], options.imports)
    {
        let (range, text) = crate::formatting::normalize_generated_edit(
            file.content(db),
            range,
            text,
            file.language(db),
            options,
        );
        transaction.edit(db, file.file_id(db), range, text)?;
    }
    transaction.validate(db)
}

/// Where the file's header ends, which a package declaration or an import
/// added to a file with neither goes after: past a shebang, a Kotlin
/// file's `@file:` annotations and the comments a blank line sets off from
/// what follows them; `None` when the file starts with its first
/// declaration. A comment with no blank line after it, or a doc comment,
/// belongs to the declaration below it, so the header ends before it.
pub(crate) fn header_end(root: &SyntaxNode, text: &str) -> Option<TextSize> {
    let mut end: Option<TextSize> = None;
    // Every token in order; `first_token` stops at an empty leading node.
    let tokens = root
        .descendants_with_tokens()
        .filter_map(|element| element.into_token());
    for current in tokens {
        if end.is_some_and(|end| current.text_range().start() < end) {
            continue;
        }
        match current.kind() {
            SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE => {}
            SyntaxKind::SHEBANG => end = Some(current.text_range().end()),
            SyntaxKind::LINE_COMMENT | SyntaxKind::BLOCK_COMMENT => {
                let after = usize::from(current.text_range().end());
                let rest = text.get(after..).unwrap_or_default();
                let gap = &rest[..rest.len() - rest.trim_start().len()];
                if gap.matches('\n').count() < 2 && !rest.trim_start().is_empty() {
                    break;
                }
                end = Some(current.text_range().end());
            }
            SyntaxKind::AT => {
                let Some(annotation) = file_annotation(&current) else {
                    break;
                };
                end = Some(annotation.text_range().end());
            }
            _ => break,
        }
    }
    end
}

/// The Kotlin `@file:` annotation whose `@` is `at`.
fn file_annotation(at: &SyntaxToken) -> Option<SyntaxNode> {
    let mut next = at.next_token();
    let mut significant = std::iter::from_fn(|| {
        while let Some(token) = next.take() {
            next = token.next_token();
            if !token.kind().is_trivia() {
                return Some(token);
            }
        }
        None
    });
    let target = significant.next()?;
    let colon = significant.next()?;
    if target.text() != "file" || colon.kind() != SyntaxKind::COLON {
        return None;
    }
    at.parent_ancestors()
        .find(|n| n.kind() == SyntaxKind::KT_ANNOTATION)
}

/// The non-trivia tokens of `node`, in order.
fn significant(node: &SyntaxNode) -> Vec<SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| !token.kind().is_trivia())
        .collect()
}

fn read_import(node: &SyntaxNode, text: &str) -> Option<Import> {
    let tokens = significant(node);
    let statement = TextRange::new(
        tokens.first()?.text_range().start(),
        tokens.last()?.text_range().end(),
    );
    // The first token is `import`; a module import's second is `module`.
    let mut rest = tokens.iter().skip(1).peekable();
    let group = if node.kind() == SyntaxKind::IMPORT_MODULE_DECL {
        rest.next();
        ImportGroup::Module
    } else if rest
        .peek()
        .is_some_and(|t| t.kind() == SyntaxKind::STATIC_KW)
    {
        rest.next();
        ImportGroup::Static
    } else {
        ImportGroup::Type
    };
    let mut path = String::new();
    let mut path_range: Option<TextRange> = None;
    let mut alias = None;
    while let Some(token) = rest.next() {
        match token.kind() {
            SyntaxKind::SEMICOLON => break,
            SyntaxKind::KT_AS_KW => {
                alias = rest.next().map(|t| SmolStr::new(t.text()));
                break;
            }
            _ => {
                path.push_str(token.text());
                path_range =
                    Some(path_range.map_or(token.text_range(), |r| r.cover(token.text_range())));
            }
        }
    }
    let path_range = path_range?;
    Some(Import {
        group,
        path: path.into(),
        alias,
        path_range,
        statement,
        line: line_of(text, statement),
    })
}

/// `statement` grown to its whole line with the line break when nothing
/// else is on the line, so deleting it leaves no blank line (REQ-8771).
fn line_of(text: &str, statement: TextRange) -> TextRange {
    let (start, end) = (usize::from(statement.start()), usize::from(statement.end()));
    let (Some(before), Some(after)) = (text.get(..start), text.get(end..)) else {
        return statement;
    };
    let line_start = before.rfind('\n').map_or(0, |n| n + 1);
    let line_end = after.find('\n').map_or(text.len(), |n| end + n + 1);
    let alone = before[line_start..].trim().is_empty() && text[end..line_end].trim().is_empty();
    let size = |n: usize| TextSize::try_from(n).ok();
    match (alone, size(line_start), size(line_end)) {
        (true, Some(from), Some(to)) => TextRange::new(from, to),
        _ => statement,
    }
}

/// The whitespace before `import` on its line.
fn indent_of<'a>(text: &'a str, import: &Import) -> &'a str {
    let before = text
        .get(usize::from(import.line.start())..usize::from(import.statement.start()))
        .unwrap_or("");
    if before.trim().is_empty() { before } else { "" }
}

/// Whether a comment sits between `start` and `end`.
fn comment_between(root: &SyntaxNode, start: TextSize, end: TextSize) -> bool {
    let mut token = match root.token_at_offset(start).right_biased() {
        Some(token) => Some(token),
        None => return false,
    };
    while let Some(current) = token {
        if current.text_range().start() >= end {
            return false;
        }
        if matches!(
            current.kind(),
            SyntaxKind::LINE_COMMENT | SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT
        ) {
            return true;
        }
        token = current.next_token();
    }
    false
}

/// `ops`, which don't overlap, as one edit over the span they cover.
fn splice(text: &str, mut ops: Vec<(TextRange, String)>) -> Option<(TextRange, String)> {
    ops.sort_by_key(|(range, _)| (range.start(), range.end()));
    let start = ops.first()?.0.start();
    let mut end = start;
    let mut out = String::new();
    for (range, insert) in ops {
        if range.start() < end {
            return None;
        }
        out.push_str(text.get(usize::from(end)..usize::from(range.start()))?);
        out.push_str(&insert);
        end = range.end();
    }
    Some((TextRange::new(start, end), out))
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;
    use vlie_common::{AliasImports, StaticImports};

    fn java(text: &str) -> (TestDb, SourceFile) {
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        (db, file)
    }

    fn kotlin(text: &str) -> (TestDb, SourceFile) {
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        (db, file)
    }

    #[test]
    fn conflicting_imports_use_the_exposed_name() {
        for (db, file) in [
            java("import a.Helper; import b.*; import static c.C.Other; class Local {}"),
            kotlin("import a.Type as Helper\nimport b.*\nclass Local"),
        ] {
            let block = ImportBlock::of(db.db(), file);
            let conflict = block.conflicting("Helper", "b.Helper").unwrap();
            assert_eq!(conflict, &block.imports()[0]);
            assert!(block.conflicting("Helper", &conflict.path).is_none());
            assert!(block.conflicting("Other", "b.Other").is_none());
            assert!(block.conflicting("Type", "b.Type").is_none());
            assert!(declares_top_level(db.db(), file, "Local"));
            assert!(!declares_top_level(db.db(), file, "Helper"));
        }
    }

    fn applied(text: &str, edit: Option<(TextRange, String)>) -> String {
        let (range, insert) = edit.unwrap();
        let mut out = text.to_owned();
        out.replace_range(std::ops::Range::<usize>::from(range), &insert);
        out
    }

    #[test]
    fn the_block_reads_each_imports_group_path_and_alias() {
        let text = "package p;\nimport module java.base;\nimport java.util.*;\nimport static java.lang.Math.max;\nclass A {}";
        let (db, file) = java(text);
        let block = ImportBlock::of(db.db(), file);
        let read: Vec<(ImportGroup, &str)> = block
            .imports()
            .iter()
            .map(|i| (i.group, i.path.as_str()))
            .collect();
        assert_eq!(
            read,
            [
                (ImportGroup::Module, "java.base"),
                (ImportGroup::Type, "java.util.*"),
                (ImportGroup::Static, "java.lang.Math.max"),
            ]
        );
        let (db, file) = kotlin("package k\nimport a.b.C as D\nclass K");
        let block = ImportBlock::of(db.db(), file);
        assert_eq!(block.imports()[0].path, "a.b.C");
        assert_eq!(block.imports()[0].alias.as_deref(), Some("D"));
    }

    /// REQ-9934: the first import of a file with no package declaration
    /// goes after its header comment and, in Kotlin, its `@file:`
    /// annotations, which must come first.
    #[test]
    fn the_first_import_of_a_default_package_file_follows_its_header() {
        let text = "/* Licensed. */\n\nclass A {}";
        let (db, file) = java(text);
        let block = ImportBlock::of(db.db(), file);
        assert_eq!(
            applied(
                text,
                block.edit(text, &[], &["b.B".into()], ImportLayout::default())
            ),
            "/* Licensed. */\n\nimport b.B;\n\nclass A {}"
        );
        let text = "@file:JvmName(\"Utils\")\n\nfun f() = 1";
        let (db, file) = kotlin(text);
        let block = ImportBlock::of(db.db(), file);
        assert_eq!(
            applied(
                text,
                block.edit(text, &[], &["b.B".into()], ImportLayout::default())
            ),
            "@file:JvmName(\"Utils\")\n\nimport b.B\n\nfun f() = 1"
        );
    }

    /// REQ-9934: a Java import goes among the type imports in path order,
    /// before the statics.
    #[test]
    fn a_java_import_goes_to_its_place_before_the_statics() {
        let text =
            "package p;\n\nimport a.First;\nimport c.Third;\n\nimport static z.Z.z;\nclass A {}";
        let (db, file) = java(text);
        let block = ImportBlock::of(db.db(), file);
        let after = applied(
            text,
            block.edit(text, &[], &["b.Second".into()], ImportLayout::default()),
        );
        assert_eq!(
            after,
            "package p;\n\nimport a.First;\nimport b.Second;\nimport c.Third;\n\nimport static z.Z.z;\nclass A {}"
        );
        let after = applied(
            text,
            block.edit(text, &[], &["d.Fourth".into()], ImportLayout::default()),
        );
        assert!(
            after.contains("import c.Third;\nimport d.Fourth;\n\nimport static"),
            "{after}"
        );
    }

    #[test]
    fn a_type_import_before_only_statics_gets_its_own_group() {
        let text = "package p;\n\nimport static z.Z.z;\nclass A {}";
        let (db, file) = java(text);
        let block = ImportBlock::of(db.db(), file);
        let after = applied(
            text,
            block.edit(text, &[], &["b.B".into()], ImportLayout::default()),
        );
        assert_eq!(
            after,
            "package p;\n\nimport b.B;\n\nimport static z.Z.z;\nclass A {}"
        );
    }

    #[test]
    fn a_file_without_imports_gets_one_after_its_package() {
        let text = "package p;\n\nclass A {}";
        let (db, file) = java(text);
        let block = ImportBlock::of(db.db(), file);
        let after = applied(
            text,
            block.edit(text, &[], &["b.B".into()], ImportLayout::default()),
        );
        assert_eq!(after, "package p;\n\nimport b.B;\n\nclass A {}");
        let text = "class A {}";
        let (db, file) = kotlin(text);
        let block = ImportBlock::of(db.db(), file);
        assert_eq!(
            applied(
                text,
                block.edit(text, &[], &["b.B".into()], ImportLayout::default())
            ),
            "import b.B\n\nclass A {}"
        );
    }

    /// ADR-0465: removing and adding in one edit keeps the untouched lines,
    /// and two adds at one place come in order.
    #[test]
    fn one_edit_removes_and_adds_without_overlap() {
        let text = "import a.A;\nimport c.C;\nclass X {}";
        let (db, file) = java(text);
        let block = ImportBlock::of(db.db(), file);
        let after = applied(
            text,
            block.edit(
                text,
                &[0],
                &["d.E".into(), "d.D".into(), "b.B".into()],
                ImportLayout::default(),
            ),
        );
        assert_eq!(
            after,
            "import b.B;\nimport c.C;\nimport d.D;\nimport d.E;\nclass X {}"
        );
    }

    /// REQ-9931: organize drops the unused and the duplicate and orders the
    /// rest into groups, and an organized block has nothing to do.
    #[test]
    fn organize_orders_and_groups_a_java_block() {
        let text = "package p;\nimport static z.Z.z;\nimport java.util.Map;\nimport java.util.List;\nimport java.util.Map;\nimport b.Unused;\nclass A {}";
        let (db, file) = java(text);
        let block = ImportBlock::of(db.db(), file);
        let unused = block.at(TextRange::at(
            TextSize::from(text.find("import b.Unused").unwrap() as u32),
            TextSize::from(1),
        ));
        let after = applied(
            text,
            block.organize(text, &[unused.unwrap()], ImportLayout::default()),
        );
        assert_eq!(
            after,
            "package p;\nimport java.util.List;\nimport java.util.Map;\n\nimport static z.Z.z;\nclass A {}"
        );
        let (db, file) = java(&after);
        assert_eq!(
            ImportBlock::of(db.db(), file).organize(&after, &[], ImportLayout::default()),
            None
        );
    }

    #[test]
    fn adding_an_unaliased_import_preserves_kotlin_layout() {
        let text = "import p.Type as Alias\n\nclass K\n";
        let (db, file) = kotlin(text);
        let block = ImportBlock::of(db.db(), file);
        let out = applied(
            text,
            block.edit(text, &[], &["p.Type".into()], ImportLayout::default()),
        );
        assert_eq!(out, "import p.Type\nimport p.Type as Alias\n\nclass K\n");
    }

    #[test]
    fn organize_orders_a_kotlin_block() {
        let text = "package k\nimport c.C\nimport a.A as Z\nimport c.C\nclass K";
        let (db, file) = kotlin(text);
        let block = ImportBlock::of(db.db(), file);
        let after = applied(text, block.organize(text, &[], ImportLayout::default()));
        assert_eq!(after, "package k\nimport a.A as Z\nimport c.C\nclass K");
        let (db, file) = kotlin(&after);
        assert_eq!(
            ImportBlock::of(db.db(), file).organize(&after, &[], ImportLayout::default()),
            None
        );
    }

    #[test]
    fn a_comment_inside_the_block_stops_organize() {
        let text = "import c.C;\n// keeps A for the plugin\nimport a.A;\nclass X {}";
        let (db, file) = java(text);
        assert_eq!(
            ImportBlock::of(db.db(), file).organize(text, &[], ImportLayout::default()),
            None
        );
    }

    fn statics_first() -> ImportLayout {
        ImportLayout::new(StaticImports::First, AliasImports::Sorted)
    }

    fn aliases_last() -> ImportLayout {
        ImportLayout::new(StaticImports::Last, AliasImports::Last)
    }

    /// REQ-3313: `static_imports = "first"` puts the static group before the
    /// type group, organize is idempotent, and the header comment stays.
    #[test]
    fn organize_follows_the_static_import_placement() {
        let text = "// Header.\npackage p;\nimport java.util.Map;\nimport static z.Z.z;\nimport java.util.List;\nimport static a.A.a;\nclass A {}";
        let (db, file) = java(text);
        let block = ImportBlock::of(db.db(), file);
        let after = applied(text, block.organize(text, &[], statics_first()));
        assert_eq!(
            after,
            "// Header.\npackage p;\nimport static a.A.a;\nimport static z.Z.z;\n\nimport java.util.List;\nimport java.util.Map;\nclass A {}"
        );
        let (db, file) = java(&after);
        let block = ImportBlock::of(db.db(), file);
        assert_eq!(block.organize(&after, &[], statics_first()), None);
        // The default placement reorders the same block.
        assert!(
            block
                .organize(&after, &[], ImportLayout::default())
                .is_some()
        );
    }

    #[test]
    fn a_java_import_joins_its_group_under_either_static_placement() {
        let text = "import static a.A.a;\n\nimport java.util.List;\nclass X {}";
        let (db, file) = java(text);
        let block = ImportBlock::of(db.db(), file);
        let after = applied(
            text,
            block.edit(text, &[], &["java.util.Map".into()], statics_first()),
        );
        assert_eq!(
            after,
            "import static a.A.a;\n\nimport java.util.List;\nimport java.util.Map;\nclass X {}"
        );
        // A type import added before any type group starts its own, after the statics.
        let text = "import static a.A.a;\nclass X {}";
        let (db, file) = java(text);
        let block = ImportBlock::of(db.db(), file);
        let after = applied(
            text,
            block.edit(text, &[], &["b.B".into()], statics_first()),
        );
        assert_eq!(after, "import static a.A.a;\n\nimport b.B;\nclass X {}");
        // Under the default, the same add lands before the statics.
        let after = applied(
            text,
            block.edit(text, &[], &["b.B".into()], ImportLayout::default()),
        );
        assert_eq!(after, "import b.B;\n\nimport static a.A.a;\nclass X {}");
    }

    /// REQ-3313: `alias_imports = "last"` moves Kotlin aliases to a trailing
    /// section, organize is idempotent, and an added import joins its section.
    #[test]
    fn kotlin_aliases_form_a_trailing_section_when_configured() {
        let text = "package k\nimport c.C\nimport a.A as Z\nimport b.B\nclass K";
        let (db, file) = kotlin(text);
        let block = ImportBlock::of(db.db(), file);
        let after = applied(text, block.organize(text, &[], aliases_last()));
        assert_eq!(
            after,
            "package k\nimport b.B\nimport c.C\n\nimport a.A as Z\nclass K"
        );
        let (db, file) = kotlin(&after);
        let block = ImportBlock::of(db.db(), file);
        assert_eq!(block.organize(&after, &[], aliases_last()), None);
        let added = applied(
            &after,
            block.edit(&after, &[], &["z.Z".into()], aliases_last()),
        );
        assert_eq!(
            added,
            "package k\nimport b.B\nimport c.C\nimport z.Z\n\nimport a.A as Z\nclass K"
        );
        // The default order has no sections, so the block is reordered by path.
        assert!(
            block
                .organize(&after, &[], ImportLayout::default())
                .is_some()
        );
    }

    /// A comment between imports stops organize under every layout, so the
    /// user's text is never moved.
    #[test]
    fn a_comment_inside_the_block_stops_organize_under_every_layout() {
        let text = "import b.B;\n// keeps A for the plugin\nimport static a.A.a;\nclass X {}";
        let (db, file) = java(text);
        let block = ImportBlock::of(db.db(), file);
        assert_eq!(block.organize(text, &[], statics_first()), None);
        let text = "import b.B\n// keeps the alias\nimport a.A as Z\nclass X";
        let (db, file) = kotlin(text);
        let block = ImportBlock::of(db.db(), file);
        assert_eq!(block.organize(text, &[], aliases_last()), None);
    }
}
