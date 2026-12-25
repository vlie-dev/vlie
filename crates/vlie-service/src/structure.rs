// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Requests the syntax tree answers: document symbols, folding, selection
//! ranges, highlights, web links and linked label editing (SPC-0282,
//! ADR-0446).
//!
//! Document symbols come from the item tree (REQ-8752), mapped back to their
//! nodes through the collector's own id order, so they are available at
//! `FullyParsed`, before any body is analyzed. The rest walk the full tree
//! of the file, which an open document already has.

use rowan::{TextRange, TextSize, WalkEvent};
use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::{Annotation, ClassItem, ClassKind, Item, MemberItem, declaration_nodes};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};

use crate::document::SyntaxDocument;
use crate::navigation::identifier_at;

/// What a document symbol declares.
#[derive(
    Copy,
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub enum SymbolKind {
    /// A class, or a Kotlin `object` other than a companion.
    Class,
    /// An interface.
    Interface,
    /// An enum class.
    Enum,
    /// A Java record.
    Record,
    /// An annotation type.
    Annotation,
    /// A Kotlin `object` or companion object.
    Object,
    /// A method of a class.
    Method,
    /// A constructor.
    Constructor,
    /// A Java field.
    Field,
    /// A Kotlin property.
    Property,
    /// An enum constant.
    EnumConstant,
    /// A top-level Kotlin function.
    Function,
    /// A Kotlin type alias.
    TypeAlias,
    /// A Java module declaration.
    Module,
}

/// One entry of the document's outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    /// The declared name.
    pub name: SmolStr,
    /// What it declares.
    pub kind: SymbolKind,
    /// The whole declaration.
    pub range: TextRange,
    /// The name inside the declaration.
    pub selection_range: TextRange,
    /// Whether it is annotated `@Deprecated`.
    pub deprecated: bool,
    /// The declarations inside it.
    pub children: Vec<Symbol>,
}

/// The outline of `file`: its declarations as a tree, in source order.
pub fn document_symbols(db: &dyn Db, document: &SyntaxDocument) -> Vec<Symbol> {
    let (tree, root) = document.declarations(db);
    let nodes = declaration_nodes(&root, document.language(db));
    let context = Outline { nodes: &nodes };
    tree.items
        .iter()
        .filter_map(|item| context.item(item))
        .collect()
}

struct Outline<'a> {
    nodes: &'a [SyntaxNode],
}

impl Outline<'_> {
    fn symbol(
        &self,
        id: vlie_def::FileAstId,
        name: &str,
        kind: SymbolKind,
        annotations: &[Annotation],
        children: Vec<Symbol>,
    ) -> Option<Symbol> {
        let node = self.nodes.get(id.0 as usize)?;
        let range = declaration_range(node);
        let selection_range = name_token(node, name)
            .map(|token| token.text_range())
            .unwrap_or(range);
        Some(Symbol {
            name: name.into(),
            kind,
            range,
            selection_range,
            deprecated: annotations.iter().any(|a| a.simple_name_is("Deprecated")),
            children,
        })
    }

    fn item(&self, item: &Item) -> Option<Symbol> {
        match item {
            Item::Class(class) => self.class(class),
            Item::Function(function) => self.symbol(
                function.ast_id,
                function.name.as_str(),
                SymbolKind::Function,
                &function.annotations,
                Vec::new(),
            ),
            Item::Property(property) => self.symbol(
                property.ast_id,
                property.name.as_str(),
                SymbolKind::Property,
                &property.annotations,
                Vec::new(),
            ),
            Item::TypeAlias(alias) => self.symbol(
                alias.ast_id,
                alias.name.as_str(),
                SymbolKind::TypeAlias,
                &alias.annotations,
                Vec::new(),
            ),
            Item::Module(module) => self.symbol(
                module.ast_id,
                module.name.as_str(),
                SymbolKind::Module,
                &[],
                Vec::new(),
            ),
        }
    }

    fn class(&self, class: &ClassItem) -> Option<Symbol> {
        let name = class.name.as_ref().map_or("Companion", |n| n.as_str());
        let kind = match class.kind {
            ClassKind::Class => SymbolKind::Class,
            ClassKind::Interface => SymbolKind::Interface,
            ClassKind::Enum => SymbolKind::Enum,
            ClassKind::Record => SymbolKind::Record,
            ClassKind::AnnotationDecl => SymbolKind::Annotation,
            ClassKind::Object | ClassKind::CompanionObject => SymbolKind::Object,
        };
        let children = class
            .members
            .iter()
            .filter_map(|member| {
                if member_ast_id(member) == class.ast_id {
                    self.implied(member, class.ast_id)
                } else {
                    self.member(member, name)
                }
            })
            .collect();
        let mut symbol = self.symbol(class.ast_id, name, kind, &class.annotations, children)?;
        // An unnamed companion is named by its `object` keyword.
        if symbol.selection_range == symbol.range
            && let Some(object) = self.nodes.get(class.ast_id.0 as usize).and_then(|node| {
                node.descendants_with_tokens()
                    .filter_map(rowan::NodeOrToken::into_token)
                    .take_while(|t| {
                        !t.parent_ancestors()
                            .take_while(|ancestor| ancestor != node)
                            .any(|n| n.kind() == SyntaxKind::KT_CLASS_BODY)
                    })
                    .find(|t| t.text() == "object")
            })
        {
            symbol.selection_range = object.text_range();
        }
        Some(symbol)
    }

    /// The symbol of a member its class implies, which shares the class's
    /// own location: a record component's field and a Kotlin constructor
    /// property at the header parameter that declares them, and nothing for
    /// the rest, such as an enum's `values` and `valueOf`, a record's
    /// accessors and canonical constructor, which no source declares. Placed
    /// at the class, they took the whole class for their range and name.
    fn implied(&self, member: &MemberItem, class: vlie_def::FileAstId) -> Option<Symbol> {
        let (name, kind, annotations) = match member {
            MemberItem::Field(field) => (&field.name, SymbolKind::Field, &field.annotations),
            MemberItem::Property(property) => {
                (&property.name, SymbolKind::Property, &property.annotations)
            }
            _ => return None,
        };
        let node = self.nodes.get(class.0 as usize)?;
        let parameter = crate::navigation::header_parameters(node).find(|p| {
            crate::navigation::header_name(p)
                .is_some_and(|t| crate::navigation::names(&t, name.as_str()))
        })?;
        Some(Symbol {
            name: name.as_str().into(),
            kind,
            range: declaration_range(&parameter),
            selection_range: crate::navigation::header_name(&parameter)?.text_range(),
            deprecated: annotations.iter().any(|a| a.simple_name_is("Deprecated")),
            children: Vec::new(),
        })
    }

    fn member(&self, member: &MemberItem, class_name: &str) -> Option<Symbol> {
        match member {
            // An initializer block declares no name to list.
            MemberItem::Initializer(_) => None,
            // Data-class component methods borrow the property parameter's ID.
            MemberItem::Method(method)
                if self.nodes.get(method.ast_id.0 as usize)?.kind()
                    == SyntaxKind::KT_CLASS_PARAM =>
            {
                None
            }
            MemberItem::Method(method) => self.symbol(
                method.ast_id,
                method.name.as_str(),
                SymbolKind::Method,
                &method.annotations,
                Vec::new(),
            ),
            MemberItem::Field(field) => self.symbol(
                field.ast_id,
                field.name.as_str(),
                SymbolKind::Field,
                &field.annotations,
                Vec::new(),
            ),
            MemberItem::Property(property) => self.symbol(
                property.ast_id,
                property.name.as_str(),
                SymbolKind::Property,
                &property.annotations,
                Vec::new(),
            ),
            MemberItem::Constructor(constructor) => self.symbol(
                constructor.ast_id,
                class_name,
                SymbolKind::Constructor,
                &constructor.annotations,
                Vec::new(),
            ),
            MemberItem::EnumConstant(constant) => {
                let children = constant
                    .body_members
                    .iter()
                    .filter_map(|m| self.member(m, constant.name.as_str()))
                    .collect();
                self.symbol(
                    constant.ast_id,
                    constant.name.as_str(),
                    SymbolKind::EnumConstant,
                    &constant.annotations,
                    children,
                )
            }
            MemberItem::Nested(class) => self.class(class),
            MemberItem::TypeAlias(alias) => self.symbol(
                alias.ast_id,
                alias.name.as_str(),
                SymbolKind::TypeAlias,
                &alias.annotations,
                Vec::new(),
            ),
        }
    }
}

/// The location the item tree gave `member`.
fn member_ast_id(member: &MemberItem) -> vlie_def::FileAstId {
    match member {
        MemberItem::Method(m) => m.ast_id,
        MemberItem::Field(f) => f.ast_id,
        MemberItem::Property(p) => p.ast_id,
        MemberItem::Constructor(c) => c.ast_id,
        MemberItem::EnumConstant(c) => c.ast_id,
        MemberItem::Initializer(i) => i.ast_id,
        MemberItem::Nested(class) => class.ast_id,
        MemberItem::TypeAlias(alias) => alias.ast_id,
    }
}

/// A declaration's range without the trivia before it, so the outline
/// highlights the declaration and not the blank lines above.
pub(crate) fn declaration_range(node: &SyntaxNode) -> TextRange {
    let start = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
        .map_or(node.text_range().start(), |t| t.text_range().start());
    TextRange::new(start, node.text_range().end())
}

/// The identifier that names declaration `node` as `name`, found in its own
/// header and never inside a body.
pub(crate) fn name_token(node: &SyntaxNode, name: &str) -> Option<SyntaxToken> {
    let mut walk = node.preorder_with_tokens();
    while let Some(event) = walk.next() {
        let WalkEvent::Enter(element) = event else {
            continue;
        };
        match element {
            rowan::NodeOrToken::Node(child) if child != *node => {
                if matches!(
                    child.kind(),
                    SyntaxKind::BLOCK
                        | SyntaxKind::BLOCK_STUB
                        | SyntaxKind::KT_BLOCK
                        | SyntaxKind::CLASS_BODY
                        | SyntaxKind::ENUM_BODY
                        | SyntaxKind::KT_CLASS_BODY
                ) {
                    walk.skip_subtree();
                }
            }
            rowan::NodeOrToken::Token(token)
                if token.kind() == SyntaxKind::IDENT && crate::navigation::names(&token, name) =>
            {
                return Some(token);
            }
            _ => {}
        }
    }
    None
}

/// What a folding range folds.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FoldKind {
    /// A comment.
    Comment,
    /// The imports.
    Imports,
    /// A block, a class body, a `switch` or `when` body or a lambda: code
    /// with no kind of its own in the protocol, whose `region` kind means a
    /// `#region` marker.
    Block,
}

/// One folding range, by byte offsets.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FoldingRange {
    /// What it folds.
    pub kind: FoldKind,
    /// The folded text.
    pub range: TextRange,
}

/// The folding ranges of `file`: its multi-line blocks and class bodies,
/// its import group, and its multi-line comments and runs of line comments
/// (REQ-8802).
pub fn folding_ranges(db: &dyn Db, document: &SyntaxDocument) -> Vec<FoldingRange> {
    let root = document.root(db);
    let text = document.text(db);
    let multiline = |range: TextRange| text[range].contains('\n');
    let mut folds = Vec::new();

    for node in root.descendants() {
        let range = match node.kind() {
            // A lambda's statements sit in a block without its braces, so
            // the lambda, braces and all, is what folds.
            SyntaxKind::KT_BLOCK
                if node
                    .parent()
                    .is_some_and(|p| p.kind() == SyntaxKind::KT_LAMBDA_EXPR) =>
            {
                continue;
            }
            SyntaxKind::BLOCK
            | SyntaxKind::KT_BLOCK
            | SyntaxKind::CLASS_BODY
            | SyntaxKind::ENUM_BODY
            | SyntaxKind::KT_CLASS_BODY
            | SyntaxKind::SWITCH_BODY
            | SyntaxKind::KT_LAMBDA_EXPR => trimmed(&node),
            // A `when` folds from its opening brace.
            SyntaxKind::KT_WHEN_EXPR => {
                let Some(brace) = node
                    .children_with_tokens()
                    .filter_map(rowan::NodeOrToken::into_token)
                    .find(|t| t.kind() == SyntaxKind::L_BRACE)
                else {
                    continue;
                };
                TextRange::new(brace.text_range().start(), trimmed(&node).end())
            }
            _ => continue,
        };
        if multiline(range) {
            folds.push(FoldingRange {
                kind: FoldKind::Block,
                range,
            });
        }
    }

    let imports: Vec<TextRange> = root
        .children()
        .filter(|n| {
            matches!(
                n.kind(),
                SyntaxKind::IMPORT_DECL | SyntaxKind::KT_IMPORT_DIRECTIVE
            )
        })
        .map(|n| trimmed(&n))
        .collect();
    if let (Some(first), Some(last)) = (imports.first(), imports.last())
        && imports.len() > 1
    {
        folds.push(FoldingRange {
            kind: FoldKind::Imports,
            range: first.cover(*last),
        });
    }

    let mut line_run: Option<TextRange> = None;
    for token in root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
    {
        match token.kind() {
            SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT => {
                if multiline(token.text_range()) {
                    folds.push(FoldingRange {
                        kind: FoldKind::Comment,
                        range: token.text_range(),
                    });
                }
            }
            SyntaxKind::LINE_COMMENT => {
                line_run = Some(match line_run {
                    Some(run) => run.cover(token.text_range()),
                    None => token.text_range(),
                });
                continue;
            }
            // Whitespace with one line break keeps a run of line comments
            // going; a blank line or any other token ends it.
            kind if kind.is_trivia() && token.text().matches('\n').count() <= 1 => continue,
            _ => {}
        }
        if let Some(run) = line_run.take()
            && multiline(run)
        {
            folds.push(FoldingRange {
                kind: FoldKind::Comment,
                range: run,
            });
        }
    }
    if let Some(run) = line_run
        && multiline(run)
    {
        folds.push(FoldingRange {
            kind: FoldKind::Comment,
            range: run,
        });
    }

    folds.sort_by_key(|f| (f.range.start(), f.range.end()));
    folds
}

/// A node's range without its leading and trailing trivia.
fn trimmed(node: &SyntaxNode) -> TextRange {
    let mut tokens = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia());
    let Some(first) = tokens.next() else {
        return node.text_range();
    };
    let last = tokens.last().unwrap_or_else(|| first.clone());
    first.text_range().cover(last.text_range())
}

/// The names in `document` that denote what the name at `offset` denotes,
/// as find references counts them (ADR-0463), with its declaration when
/// this file holds it; where no name resolves, and in a library document,
/// whose body isn't analyzed, every identifier with the same text, the
/// syntax tree's answer to document highlight (REQ-8802).
pub fn highlights(db: &dyn Db, document: &SyntaxDocument, offset: TextSize) -> Vec<TextRange> {
    if let SyntaxDocument::File(file) = document
        && crate::semantic(db)
        && let Some(found) = resolved_highlights(db, *file, offset)
    {
        return found;
    }
    let root = document.root(db);
    let Some(target) = identifier_at(&root, offset) else {
        return Vec::new();
    };
    root.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT && crate::navigation::same_name(t, &target))
        .map(|t| t.text_range())
        .collect()
}

/// The uses of the symbols at `offset` in `file`, or `None` when no name
/// there resolves to one with a use.
fn resolved_highlights(db: &dyn Db, file: SourceFile, offset: TextSize) -> Option<Vec<TextRange>> {
    use crate::references::{class_constructors, reference_declaration};

    let index = crate::file_references(db, file);
    let mut ranges: Vec<TextRange> = Vec::new();
    for symbol in crate::symbols_at(db, file, offset) {
        for named in std::iter::once(symbol).chain(class_constructors(db, &symbol)) {
            ranges.extend(index.of(&named).iter().map(|&(range, _)| range));
        }
        if let Some(target) = reference_declaration(db, &symbol)
            && vlie_salsa::same_declaring_file(db, target.file, file.file_id(db))
        {
            ranges.push(target.focus_range);
        }
    }
    ranges.sort_by_key(|r| r.start());
    ranges.dedup();
    (!ranges.is_empty()).then_some(ranges)
}

mod labels;
mod links;
mod selection;

pub use labels::linked_label_ranges;
pub(crate) use links::resolve_reference;
pub use links::{LinkTarget, document_link_destination, document_links};
pub use selection::selection_ranges;

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_common::Language;
    use vlie_salsa::TestDb;

    fn java(text: &str) -> (TestDb, SyntaxDocument) {
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        (db, SyntaxDocument::File(file))
    }

    fn offset(text: &str, needle: &str) -> TextSize {
        TextSize::from(text.find(needle).unwrap() as u32)
    }

    /// REQ-8752: the outline is the item tree as a tree, with each name's
    /// own range.
    #[test]
    fn document_symbols_follow_the_item_tree() {
        let text = "class A {\n  int x, y;\n  @Deprecated void f() {}\n  enum E { ONE }\n}\n";
        let (db, file) = java(text);
        let symbols = document_symbols(db.db(), &file);
        assert_eq!(symbols.len(), 1);
        let class = &symbols[0];
        assert_eq!((class.name.as_str(), class.kind), ("A", SymbolKind::Class));
        assert_eq!(&text[class.selection_range], "A");
        let children: Vec<(&str, SymbolKind, bool)> = class
            .children
            .iter()
            .map(|s| (s.name.as_str(), s.kind, s.deprecated))
            .collect();
        assert_eq!(
            children,
            [
                ("x", SymbolKind::Field, false),
                ("y", SymbolKind::Field, false),
                ("f", SymbolKind::Method, true),
                ("E", SymbolKind::Enum, false),
            ]
        );
        assert_eq!(&text[class.children[1].selection_range], "y");
        assert_eq!(class.children[3].children[0].name, "ONE");
    }

    #[test]
    fn document_symbols_keep_methods_after_an_open_java_body() {
        let text = "class A {\n  void a() { int x;\n  public void b() {}\n  void c() {}\n}\n";
        let (db, file) = java(text);
        let symbols = document_symbols(db.db(), &file);
        assert_eq!(symbols.len(), 1);
        let children: Vec<_> = symbols[0]
            .children
            .iter()
            .map(|symbol| {
                (
                    symbol.name.as_str(),
                    symbol.kind,
                    &text[symbol.selection_range],
                )
            })
            .collect();
        assert_eq!(
            children,
            [
                ("a", SymbolKind::Method, "a"),
                ("b", SymbolKind::Method, "b"),
                ("c", SymbolKind::Method, "c"),
            ]
        );
    }

    /// BUG-0920: a member its class implies, which shares the class's own
    /// location, is listed at the header parameter that declares it, or not
    /// at all, never with the whole class as its range and name.
    #[test]
    fn implied_members_are_listed_where_they_are_declared() {
        let text = "enum E { ONE }\nrecord R(int x) { }\n";
        let (db, file) = java(text);
        let symbols = document_symbols(db.db(), &file);
        let names = |s: &Symbol| -> Vec<(String, SymbolKind)> {
            s.children
                .iter()
                .map(|c| (c.name.to_string(), c.kind))
                .collect()
        };
        assert_eq!(
            names(&symbols[0]),
            [("ONE".to_owned(), SymbolKind::EnumConstant)]
        );
        assert_eq!(names(&symbols[1]), [("x".to_owned(), SymbolKind::Field)]);
        let x = &symbols[1].children[0];
        assert_eq!(&text[x.range], "int x");
        assert_eq!(&text[x.selection_range], "x");

        let kotlin = "class P(val size: Int, step: Int) {\n  companion object {\n    fun make() = P(1, 2)\n  }\n}\n";
        let mut db = TestDb::new();
        let file = SyntaxDocument::File(db.add_file_at("P.kt", kotlin, Language::Kotlin).0);
        let symbols = document_symbols(db.db(), &file);
        let class = &symbols[0];
        let size = class.children.iter().find(|c| c.name == "size").unwrap();
        assert_eq!(&kotlin[size.range], "val size: Int");
        let companion = class
            .children
            .iter()
            .find(|c| c.name == "Companion")
            .unwrap();
        assert_eq!(&kotlin[companion.selection_range], "object");
    }

    #[test]
    fn folding_covers_bodies_imports_and_comments() {
        let text = "import a.B;\nimport a.C;\n// one\n// two\nclass A {\n  void f() {\n    int x;\n  }\n}\n";
        let (db, file) = java(text);
        let folds = folding_ranges(db.db(), &file);
        let kinds: Vec<FoldKind> = folds.iter().map(|f| f.kind).collect();
        assert!(kinds.contains(&FoldKind::Imports), "{folds:?}");
        assert!(kinds.contains(&FoldKind::Comment), "{folds:?}");
        assert_eq!(kinds.iter().filter(|k| **k == FoldKind::Block).count(), 2);
    }

    /// BUG-0925: a `switch` body, a `when` body and a Kotlin lambda fold,
    /// the lambda with its braces (REQ-8802).
    #[test]
    fn switches_whens_and_lambdas_fold() {
        let text = "class A {\n  int f(int x) {\n    switch (x) {\n      case 1:\n        return 1;\n    }\n    return 0;\n  }\n}\n";
        let (db, file) = java(text);
        let folded: Vec<&str> = folding_ranges(db.db(), &file)
            .iter()
            .map(|f| &text[f.range])
            .collect();
        assert!(
            folded.iter().any(|f| f.starts_with("{\n      case 1")),
            "{folded:?}"
        );

        let kotlin = "fun f(x: Int) = buildString {\n    when (x) {\n        1 -> append(\"one\")\n        else -> append(\"other\")\n    }\n}\n";
        let mut db = TestDb::new();
        let file = SyntaxDocument::File(db.add_file_at("F.kt", kotlin, Language::Kotlin).0);
        let folded: Vec<&str> = folding_ranges(db.db(), &file)
            .iter()
            .map(|f| &kotlin[f.range])
            .collect();
        assert!(
            folded
                .iter()
                .any(|f| f.starts_with("{\n    when") && f.ends_with('}')),
            "{folded:?}"
        );
        assert!(
            folded.iter().any(|f| f.starts_with("{\n        1 ->")),
            "{folded:?}"
        );
    }

    #[test]
    fn highlights_find_the_same_identifier() {
        let text = "class A { int n; int g() { return n + n; } }";
        let (db, file) = java(text);
        assert_eq!(highlights(db.db(), &file, offset(text, "n;")).len(), 3);
    }

    /// REQ-9851: a label is linked with its `break` and `continue` uses.
    #[test]
    fn a_label_links_to_its_jumps() {
        let text =
            "class A { void f() { outer: for (;;) { if (true) break outer; continue outer; } } }";
        let (db, file) = java(text);
        let ranges = linked_label_ranges(db.db(), &file, offset(text, "outer:"));
        assert_eq!(ranges.len(), 3, "{ranges:?}");
    }

    #[test]
    fn repeated_labels_in_initializers_and_lambdas_bind_their_own_jumps() {
        let text = "class A { static { a: { break a; } a: { break a; } } Runnable r = () -> { a: { break a; } }; }";
        let (db, file) = java(text);
        let starts: Vec<_> = text.match_indices("a:").map(|(i, _)| i).collect();
        let ends: Vec<_> = text.match_indices("a;").map(|(i, _)| i).collect();
        for (start, end) in starts.into_iter().zip(ends) {
            let at = TextSize::try_from(end).unwrap();
            let found = linked_label_ranges(db.db(), &file, at);
            assert_eq!(found.len(), 2, "{found:?}");
            assert_eq!(usize::from(found[0].start()), start);
            assert_eq!(found[1].start(), at);
        }
        let text = "class A { init { a@ while(true) { break@a }; a@ while(true) { continue@a } } }";
        let mut db = TestDb::new();
        let file = SyntaxDocument::File(db.add_kotlin(text).0);
        let found = linked_label_ranges(db.db(), &file, offset(text, "a@"));
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[1].start(), offset(text, "a }"));
    }

    #[test]
    fn urls_end_where_the_address_does() {
        use super::links::urls;
        let text = "// see https://example.com/a?b=1, and (http://x.org/p).";
        let found: Vec<&str> = urls(text).into_iter().map(|(_, u)| u).collect();
        assert_eq!(found, ["https://example.com/a?b=1", "http://x.org/p"]);
        assert!(urls("https://").is_empty());
    }
}
