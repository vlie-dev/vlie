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

use std::borrow::Cow;
use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
pub use vlie_formatter::imports::ImportKind as ImportGroup;
use vlie_formatter::imports::{ImportKey, ImportLayout};
use vlie_parse_queries::token_cache::TokenSnapshot;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use crate::formatting::{FormatOptions, line_ending, with_line_ending};
use header::{Header, is_comment};
use lines::{indent_of, line_break_after, line_of, only_separates, splice, with_comments};

mod header;
mod lines;
mod organize;
pub mod resolution;

pub use header::header_end;
pub use organize::{Changes, organized_edit};
pub use resolution::Decl;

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
    /// The declaration, from `import` to its last token.
    pub statement: TextRange,
    /// The declaration's whole line with its line break, when nothing else
    /// is on the line, else the declaration alone: what removing it deletes.
    pub line: TextRange,
    /// The declaration with the comments before and after it on its line.
    commented: TextRange,
    /// The comments between its tokens.
    inner_comments: Vec<TextRange>,
}

impl Import {
    fn key(&self) -> ImportKey<'_> {
        ImportKey {
            kind: self.group,
            path: self.path.as_str(),
            alias: self.alias.as_deref(),
        }
    }

    /// Whether it is a single type import that binds `name`, its alias
    /// included, to another path than `fqn`.
    pub fn takes_name(&self, name: &str, fqn: &str) -> bool {
        self.group == ImportGroup::Type
            && !self.is_on_demand()
            && self
                .alias
                .as_deref()
                .or_else(|| names(&self.path).next_back())
                == Some(name)
            && !names(&self.path).eq(names(fqn))
    }

    /// Whether it brings the type `fqn` into scope under its own name.
    pub fn binds_type(&self, fqn: &str) -> bool {
        self.group == ImportGroup::Type
            && self.alias.is_none()
            && match self.path.strip_suffix(".*") {
                Some(imported) => fqn
                    .rsplit_once('.')
                    .is_some_and(|(package, _)| names(imported).eq(names(package))),
                None => names(&self.path).eq(names(fqn)),
            }
    }

    /// Whether it imports on demand.
    pub fn is_on_demand(&self) -> bool {
        self.path.ends_with(".*")
    }
}

/// A file's import block: its imports in source order, where an added
/// import goes when there are none, and whether the block holds more than its
/// imports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportBlock {
    language: Language,
    imports: Vec<Import>,
    /// Whether a comment or code sits between two imports, or a comment shares
    /// the line of the first or last one. Printing the block from its imports alone would
    /// drop that text or hand it to another import.
    interleaved: bool,
    /// The end of the package declaration with the comment that ends its
    /// line, or of the header of a file with none.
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
pub fn declares_top_level(db: &dyn Db, file: SourceFile, name: &str) -> bool {
    vlie_item_tree::queries::item_tree(db, file)
        .items
        .iter()
        .any(|item| match item {
            vlie_item_tree::Item::Class(class) => {
                class.name.as_ref().is_some_and(|n| n.as_str() == name)
            }
            vlie_item_tree::Item::TypeAlias(alias) => alias.name.as_str() == name,
            _ => false,
        })
}

/// Whether `file` declares a class named `name`, at the top level or nested
/// at any depth.
pub fn declares_type(db: &dyn Db, file: SourceFile, name: &str) -> bool {
    fn named(class: &vlie_item_tree::ClassItem, name: &str) -> bool {
        class.name.as_ref().is_some_and(|n| n.as_str() == name)
            || class.members.iter().any(|member| match member {
                vlie_item_tree::MemberItem::Nested(nested) => named(nested, name),
                _ => false,
            })
    }
    declares_top_level(db, file, name)
        || vlie_item_tree::queries::item_tree(db, file)
            .items
            .iter()
            .any(|item| matches!(item, vlie_item_tree::Item::Class(class) if named(class, name)))
}

impl ImportBlock {
    /// The single type import binding `name` to a different path, including a Kotlin alias.
    pub fn conflicting(&self, name: &str, fqn: &str) -> Option<&Import> {
        self.imports
            .iter()
            .find(|import| import.takes_name(name, fqn))
    }

    /// Whether a single-type or on-demand import of the package already
    /// brings the type `fqn` into scope under its own name.
    pub fn imports_type(&self, fqn: &str) -> bool {
        self.imports.iter().any(|import| import.binds_type(fqn))
    }

    /// The import block of `file`, read from its syntax tree.
    pub fn of(db: &dyn Db, file: SourceFile) -> ImportBlock {
        let parse = vlie_parse_queries::queries::full_cst(db, file);
        let root = SyntaxNode::new_root(parse.green().clone());
        ImportBlock::read(&root, file.content(db), file.language(db), &|| {
            leaves_comment_open(&vlie_parse_queries::queries::lexed(db, file))
        })
    }

    /// Read imports from staged source text, with the same parser as a workspace file.
    pub fn from_text(path: &str, text: &str, language: Language) -> ImportBlock {
        let parse = vlie_parse_queries::parse_text(
            path,
            text,
            language,
            vlie_parse_queries::ParseMode::Full,
        );
        let root = SyntaxNode::new_root(parse.green().clone());
        Self::read(&root, text, language, &|| {
            leaves_comment_open(&TokenSnapshot::lex(language, Arc::from(text)))
        })
    }

    /// Whether `path` is the exact dotted or wildcard path of one type import.
    pub fn valid_path(path: &str, language: Language) -> bool {
        if path.is_empty() || path.split('.').any(str::is_empty) {
            return false;
        }
        let text = if language == Language::Java {
            format!("import {path};")
        } else {
            format!("import {path}\n")
        };
        let parse = vlie_parse_queries::parse_text(
            "",
            &text,
            language,
            vlie_parse_queries::ParseMode::Full,
        );
        if !parse.errors.is_empty() {
            return false;
        }
        let root = SyntaxNode::new_root(parse.green().clone());
        matches!(Self::read(&root, &text, language, &|| false).imports.as_slice(), [import]
            if import.group == ImportGroup::Type && import.alias.is_none() && import.path == path)
    }

    /// The block of the file `root` with the text `text`. `open` tells whether
    /// a comment that ends the file misses its own end.
    fn read(
        root: &SyntaxNode,
        text: &str,
        language: Language,
        open: &dyn Fn() -> bool,
    ) -> ImportBlock {
        let mut imports = Vec::new();
        let mut package_end = None;
        // The parser puts the package declaration and every import directly
        // under the root.
        for node in root.children() {
            match node.kind() {
                SyntaxKind::PACKAGE_DECL | SyntaxKind::KT_PACKAGE_DIRECTIVE => {
                    package_end =
                        package_end.or_else(|| Some(significant(&node).pop()?.text_range().end()));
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
        let statements: Vec<TextRange> = imports.iter().map(|import| import.statement).collect();
        let header = Header::new(root, &statements, package_end.unwrap_or_default(), open);
        for import in &mut imports {
            import.commented = header.commented(import.statement);
        }
        // With no package declaration, an import goes after the header.
        let package_end = package_end
            .map(|end| header.after_comments(end))
            .or_else(|| header_end(root, text));
        let interleaved = imports
            .windows(2)
            .any(|pair| !only_separates(text, pair[0].statement.end(), pair[1].statement.start()))
            || imports
                .first()
                .is_some_and(|first| first.commented.start() < first.statement.start())
            || imports
                .last()
                .is_some_and(|last| last.statement.end() < last.commented.end());
        ImportBlock {
            language,
            imports,
            interleaved,
            package_end,
        }
    }

    /// `path` as an import of the block's language spells it: with backticks
    /// around each name that Kotlin reads only in them.
    fn spelled<'p>(&self, path: &'p str) -> Cow<'p, str> {
        if !self.language.is_kotlin() {
            return Cow::Borrowed(path);
        }
        vlie_ide_symbol_queries::identifier::kotlin_path(path)
    }

    /// The imports, in source order.
    pub fn imports(&self) -> &[Import] {
        &self.imports
    }

    /// The index of the import whose declaration `range` touches, as an
    /// unused-import diagnostic reports it.
    pub fn at(&self, range: TextRange) -> Option<usize> {
        let start = self
            .imports
            .partition_point(|import| import.statement.end() < range.start());
        self.imports[start..]
            .iter()
            .take_while(|import| import.statement.start() <= range.end())
            .position(|import| {
                import
                    .statement
                    .intersect(range)
                    .is_some_and(|i| !i.is_empty())
                    || import.statement.contains_range(range)
                    || range.contains_range(import.statement)
            })
            .map(|i| start + i)
    }

    /// The deletion for one unused-import fix, including its line and a
    /// trailing blank line if the deletion empties the block.
    pub fn remove_one(&self, text: &str, range: TextRange) -> Option<TextRange> {
        let index = self.at(range)?;
        Some(self.removal_range(text, index, self.imports.len() == 1))
    }

    fn removal_range(&self, text: &str, index: usize, emptied: bool) -> TextRange {
        let line = self.imports[index].line;
        if emptied && index + 1 == self.imports.len() {
            let rest = &text[usize::from(line.end())..];
            if let Some(blank) = ["\r\n", "\n"].into_iter().find(|nl| rest.starts_with(nl)) {
                return TextRange::new(line.start(), line.end() + TextSize::of(blank));
            }
        }
        line
    }

    /// The formatted insertion of one type import into this block.
    pub fn add_one(
        &self,
        text: &str,
        fqn: &SmolStr,
        options: &FormatOptions,
    ) -> Option<(TextRange, String)> {
        // The layout formats each statement and insertion places it in its
        // section. The action validator parses the resulting edit once.
        self.edit(text, &[], std::slice::from_ref(fqn), options.imports)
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
    /// `repath` the path beside it, keeping its `static`, its alias and its
    /// wildcard but not its place: it leaves where it was and returns at its
    /// place in the order of the new path, as an added import does, so the
    /// one edit carries every change to the block, no two overlap, and the
    /// block stays in the layout's order. The comments on its line go with it.
    pub fn edit_repathing(
        &self,
        text: &str,
        remove: &[usize],
        add: &[SmolStr],
        repath: &[(usize, SmolStr)],
        layout: ImportLayout,
    ) -> Option<(TextRange, String)> {
        let mut removed: FxHashSet<usize> = remove.iter().copied().collect();
        let repathed: Vec<(usize, Cow<'_, str>)> = repath
            .iter()
            .filter(|(i, _)| !removed.contains(i) && *i < self.imports.len())
            .map(|(i, path)| (*i, self.spelled(path)))
            .collect();
        removed.extend(repathed.iter().map(|(i, _)| *i));
        let kept: Vec<usize> = (0..self.imports.len())
            .filter(|i| !removed.contains(i))
            .collect();
        let kept_keys: FxHashSet<ImportKey<'_>> =
            kept.iter().map(|&i| self.imports[i].key()).collect();
        let added: Vec<Cow<'_, str>> = add.iter().map(|path| self.spelled(path)).collect();
        // Each key with the import it replaces.
        let mut adds: Vec<(ImportKey<'_>, Option<usize>)> = added
            .iter()
            .map(|path| {
                let key = ImportKey {
                    kind: ImportGroup::Type,
                    path,
                    alias: None,
                };
                (key, None)
            })
            .chain(repathed.iter().map(|(i, path)| {
                let key = ImportKey {
                    kind: self.imports[*i].group,
                    path,
                    alias: self.imports[*i].alias.as_deref(),
                };
                (key, Some(*i))
            }))
            .filter(|(key, _)| !kept_keys.contains(key))
            .collect();
        adds.sort_by(|a, b| layout.compare(self.language, a.0, b.0));
        adds.dedup_by(|a, b| a.0 == b.0);
        // A moved import leaves its place, so the block is laid out again
        // whole, where the text between imports is the blank lines of its
        // sections alone, and any other block is edited in place.
        if !repathed.is_empty() && !self.interleaved {
            let mut seen = FxHashSet::default();
            let mut moved = FxHashSet::default();
            let mut entries: Vec<(ImportKey<'_>, String)> = kept
                .iter()
                .map(|&i| &self.imports[i])
                .filter(|import| seen.insert(import.key()))
                .filter_map(|import| {
                    let statement = text.get(std::ops::Range::<usize>::from(import.statement))?;
                    Some((import.key(), statement.to_owned()))
                })
                .collect();
            entries.extend(adds.iter().filter(|(key, _)| seen.insert(*key)).map(
                |&(key, replaced)| {
                    let statement = layout.format_statement(self.language, key);
                    // An on-demand import can become several, of which
                    // the first takes the comments.
                    let statement = match replaced {
                        Some(i) if moved.insert(i) => {
                            with_comments(text, &self.imports[i], &statement)
                        }
                        _ => statement,
                    };
                    (key, statement)
                },
            ));
            return self.rewrite(text, entries, layout);
        }
        self.edit_in_place(text, removed, &kept, &adds, layout)
    }

    /// The edit that deletes the imports at `removed` and inserts `adds`,
    /// each with the import it replaces, among those at `kept`, in the
    /// layout's order.
    fn edit_in_place(
        &self,
        text: &str,
        mut removed: FxHashSet<usize>,
        kept: &[usize],
        adds: &[(ImportKey<'_>, Option<usize>)],
        layout: ImportLayout,
    ) -> Option<(TextRange, String)> {
        // A block that empties takes the blank line after it along, so the
        // header isn't left with two.
        let emptied = kept.is_empty() && adds.is_empty();
        let mut ops: Vec<(TextRange, String)> = Vec::new();
        let mut pending: Option<(Anchor, Vec<String>)> = None;
        for &(key, replaced) in adds {
            let anchor = self.anchor(kept, key, layout);
            let mut statement = layout.format_statement(self.language, key);
            if let Some(i) = replaced {
                // As above, the first takes the comments.
                let import = &self.imports[i];
                if removed.remove(&i) {
                    statement = with_comments(text, import, &statement);
                    ops.push((line_of(text, import.commented), String::new()));
                }
            }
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
        ops.extend(
            removed
                .into_iter()
                .filter(|&i| i < self.imports.len())
                .map(|i| (self.removal_range(text, i, emptied), String::new())),
        );
        splice(text, ops)
    }

    /// The edit that organizes the block: drops the imports at `remove` and
    /// the duplicates, and orders the rest, rewriting the block's lines and
    /// nothing else (REQ-9931). `None` when the block is organized already,
    /// or when it holds a comment or code besides its imports, which ordering
    /// it would lose or hand to another import.
    pub fn organize(
        &self,
        text: &str,
        remove: &[usize],
        layout: ImportLayout,
    ) -> Option<(TextRange, String)> {
        self.organize_adding(text, remove, &[], layout)
    }

    /// [`ImportBlock::organize`] that also imports `added`. A block that
    /// holds more than its imports takes only the added types, in place.
    pub(super) fn organize_adding(
        &self,
        text: &str,
        remove: &[usize],
        added: &[Decl],
        layout: ImportLayout,
    ) -> Option<(TextRange, String)> {
        // Only an import that exists can be expanded into static ones, so a
        // block with none takes types alone.
        if self.interleaved || self.imports.is_empty() {
            let types: Vec<SmolStr> = added.iter().map(|decl| decl.path.clone()).collect();
            return self.edit(text, &[], &types, layout);
        }
        let remove: FxHashSet<usize> = remove.iter().copied().collect();
        let mut seen = FxHashSet::default();
        let entries: Option<Vec<(ImportKey<'_>, String)>> = self
            .imports
            .iter()
            .enumerate()
            .filter(|(i, import)| {
                !remove.contains(i)
                    && seen.insert(normalized_import_key(self.language, import.key()))
            })
            .map(|(_, import)| {
                let statement = text.get(std::ops::Range::<usize>::from(import.statement))?;
                Some((import.key(), statement.to_owned()))
            })
            .collect();
        let mut entries = entries?;
        let spelled: Vec<(ImportGroup, String)> = added
            .iter()
            .map(|decl| (decl.group, self.spelled(&decl.path).into_owned()))
            .collect();
        for (group, path) in &spelled {
            let key = ImportKey {
                kind: *group,
                path: path.as_str(),
                alias: None,
            };
            if seen.insert(normalized_import_key(self.language, key)) {
                entries.push((key, layout.format_statement(self.language, key)));
            }
        }
        self.rewrite(text, entries, layout)
    }
}

/// Semantic identity of an import for deduplication: strips optional or
/// mandatory Kotlin backticks around path segments and aliases so
/// ``import p.`Foo` `` and `import p.Foo` are recognized as the same import
/// while preserving the kept statement's source spelling.
fn normalized_import_key(
    language: Language,
    key: ImportKey<'_>,
) -> (ImportGroup, String, Option<String>) {
    if !language.is_kotlin() {
        return (key.kind, key.path.to_owned(), key.alias.map(str::to_owned));
    }
    fn strip(seg: &str) -> &str {
        seg.strip_prefix('`')
            .and_then(|s| s.strip_suffix('`'))
            .unwrap_or(seg)
    }
    let path = key.path.split('.').map(strip).collect::<Vec<_>>().join(".");
    let alias = key.alias.map(|a| strip(a).to_owned());
    (key.kind, path, alias)
}

impl ImportBlock {
    /// The edit that replaces the block with `entries` in the layout's
    /// order, each a key and the statement to print, and the blank line of
    /// each section break between them; `None` when that is the block's
    /// text already.
    fn rewrite(
        &self,
        text: &str,
        mut entries: Vec<(ImportKey<'_>, String)>,
        layout: ImportLayout,
    ) -> Option<(TextRange, String)> {
        let (first, last) = (self.imports.first()?, self.imports.last()?);
        entries.sort_by(|a, b| layout.compare(self.language, a.0, b.0));
        let (range, organized) = if entries.is_empty() {
            (
                TextRange::new(first.line.start(), last.line.end()),
                String::new(),
            )
        } else {
            let indent = indent_of(text, first);
            let mut out = String::new();
            for (n, (key, statement)) in entries.iter().enumerate() {
                if n > 0 {
                    let gap = if layout.same_section(self.language, entries[n - 1].0, *key) {
                        "\n"
                    } else {
                        "\n\n"
                    };
                    out.push_str(gap);
                    out.push_str(indent);
                }
                out.push_str(statement);
            }
            if let Some((_, statement)) = entries.last() {
                out.push_str(line_break_after(text, last.statement.end(), statement));
            }
            (
                TextRange::new(first.statement.start(), last.statement.end()),
                out,
            )
        };
        let organized = with_line_ending(organized, line_ending(text));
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
        let break_at = |end| match statements.last() {
            Some(last) => line_break_after(text, end, last),
            None => "",
        };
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
                (TextRange::empty(import.commented.start()), out)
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
                let end = import.commented.end();
                out.push_str(break_at(end));
                (TextRange::empty(end), out)
            }
            Anchor::BeforeSection(i) => {
                let import = &self.imports[i];
                let indent = indent_of(text, import);
                let joined = statements.join(&format!("\n{indent}"));
                (
                    TextRange::empty(import.commented.start()),
                    format!("{joined}\n\n{indent}"),
                )
            }
            Anchor::AfterSection(i) => {
                let import = &self.imports[i];
                let indent = indent_of(text, import);
                let joined = statements.join(&format!("\n{indent}"));
                let end = import.commented.end();
                let after = break_at(end);
                (
                    TextRange::empty(end),
                    format!("\n\n{indent}{joined}{after}"),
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
                let line = line_of(text, import.commented);
                (TextRange::empty(line.start()), out)
            }
            Anchor::AfterPackage(end) => (
                TextRange::empty(end),
                format!("\n\n{}{}", statements.join("\n"), break_at(end)),
            ),
            Anchor::FileStart => (
                TextRange::empty(TextSize::from(0)),
                format!("{}\n\n", statements.join("\n")),
            ),
        }
    }
}

/// The non-trivia tokens of `node`, in order.
fn significant(node: &SyntaxNode) -> Vec<SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| !token.kind().is_trivia())
        .collect()
}

/// Whether a comment in the file of `lexed` has no end, so it takes in the
/// rest of the file.
fn leaves_comment_open(lexed: &TokenSnapshot) -> bool {
    lexed.diagnostics().iter().any(|fault| {
        matches!(
            fault.kind,
            DiagnosticKind::JUnterminatedBlockComment | DiagnosticKind::KUnterminatedBlockComment
        )
    })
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
    let mut alias = None;
    while let Some(token) = rest.next() {
        match token.kind() {
            SyntaxKind::SEMICOLON => break,
            SyntaxKind::KT_AS_KW => {
                alias = rest
                    .next()
                    .map(|t| SmolStr::new(vlie_parse_queries::identifier_name(t.text())));
                break;
            }
            _ => {
                path.push_str(token.text());
            }
        }
    }
    if path.is_empty() {
        return None;
    }
    Some(Import {
        group,
        path: path.into(),
        alias,
        statement,
        line: line_of(text, statement),
        commented: statement,
        inner_comments: node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(is_comment)
            .map(|token| token.text_range())
            .filter(|range| statement.contains_range(*range))
            .collect(),
    })
}

/// The names of the dotted `path`, without the backticks Kotlin writes some
/// in.
fn names(path: &str) -> impl DoubleEndedIterator<Item = &str> {
    path.split('.').map(vlie_parse_queries::identifier_name)
}
