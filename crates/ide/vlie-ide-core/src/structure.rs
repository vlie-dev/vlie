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

pub use vlie_analysis::navigation::declaration_range;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_syntax_kind::SyntaxKind;
use vlie_def::{Annotation, ClassItem, ClassKind, Item, MemberItem, declaration_nodes};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, VlieDatabase};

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

impl From<vlie_stubs::LibrarySymbolKind> for SymbolKind {
    fn from(kind: vlie_stubs::LibrarySymbolKind) -> Self {
        match kind {
            vlie_stubs::LibrarySymbolKind::Class => SymbolKind::Class,
            vlie_stubs::LibrarySymbolKind::Interface => SymbolKind::Interface,
            vlie_stubs::LibrarySymbolKind::Enum => SymbolKind::Enum,
            vlie_stubs::LibrarySymbolKind::Record => SymbolKind::Record,
            vlie_stubs::LibrarySymbolKind::Annotation => SymbolKind::Annotation,
            vlie_stubs::LibrarySymbolKind::Object => SymbolKind::Object,
            vlie_stubs::LibrarySymbolKind::Method => SymbolKind::Method,
            vlie_stubs::LibrarySymbolKind::Field => SymbolKind::Field,
            vlie_stubs::LibrarySymbolKind::Property => SymbolKind::Property,
            vlie_stubs::LibrarySymbolKind::EnumConstant => SymbolKind::EnumConstant,
        }
    }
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
    /// The name inside the declaration, or an empty range at its start when
    /// it writes none.
    pub selection_range: TextRange,
    /// Whether it is annotated `@Deprecated`.
    pub deprecated: bool,
    /// The declarations inside it.
    pub children: Vec<Symbol>,
}

/// The outline of `document`: its declarations as a tree, in source order. A
/// declaration whose name isn't written, as in `class { int x; }`, has
/// nothing to show, so the declarations inside it stand in its place.
pub fn document_symbols(db: &dyn Db, document: &SyntaxDocument) -> Vec<Symbol> {
    let (tree, root) = document.declarations(db);
    let nodes = declaration_nodes(&root, document.language(db));
    let context = Outline { nodes: &nodes };
    let mut out = Vec::with_capacity(tree.items.len());
    for item in tree.items.iter() {
        context.item(item, &mut out);
    }
    out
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
        if name.is_empty() {
            return None;
        }
        let node = self.nodes.get(id.0 as usize)?;
        let range = declaration_range(node);
        let selection_range =
            selection_range(node, name, kind).unwrap_or_else(|| TextRange::empty(range.start()));
        Some(Symbol {
            name: name.into(),
            kind,
            range: range.cover(selection_range),
            selection_range,
            deprecated: deprecated(annotations),
            children,
        })
    }

    fn item(&self, item: &Item, out: &mut Vec<Symbol>) {
        let (id, name, kind, annotations) = match item {
            Item::Class(class) => return self.class(class, out),
            Item::Function(function) => (
                function.ast_id,
                function.name.as_str(),
                SymbolKind::Function,
                &function.annotations[..],
            ),
            Item::Property(property) => (
                property.ast_id,
                property.name.as_str(),
                SymbolKind::Property,
                &property.annotations[..],
            ),
            Item::TypeAlias(alias) => (
                alias.ast_id,
                alias.name.as_str(),
                SymbolKind::TypeAlias,
                &alias.annotations[..],
            ),
            Item::Module(module) => (
                module.ast_id,
                module.name.as_str(),
                SymbolKind::Module,
                &[][..],
            ),
        };
        out.extend(self.symbol(id, name, kind, annotations, Vec::new()));
    }

    fn class(&self, class: &ClassItem, out: &mut Vec<Symbol>) {
        let name = match &class.name {
            Some(name) => name.as_str(),
            None if class.kind == ClassKind::CompanionObject => "Companion",
            None => "",
        };
        let kind = match class.kind {
            ClassKind::Class => SymbolKind::Class,
            ClassKind::Interface => SymbolKind::Interface,
            ClassKind::Enum => SymbolKind::Enum,
            ClassKind::Record => SymbolKind::Record,
            ClassKind::AnnotationDecl => SymbolKind::Annotation,
            ClassKind::Object | ClassKind::CompanionObject => SymbolKind::Object,
        };
        let mut children = Vec::new();
        for member in class.members.iter() {
            if member_ast_id(member) == class.ast_id {
                children.extend(self.implied(member, class.ast_id));
            } else {
                self.member(member, name, &mut children);
            }
        }
        if name.is_empty() {
            out.append(&mut children);
        } else {
            out.extend(self.symbol(class.ast_id, name, kind, &class.annotations, children));
        }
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
            deprecated: deprecated(annotations),
            children: Vec::new(),
        })
    }

    fn member(&self, member: &MemberItem, class_name: &str, out: &mut Vec<Symbol>) {
        let mut children = Vec::new();
        let (id, name, kind, annotations) = match member {
            // An initializer block declares no name to list.
            MemberItem::Initializer(_) => return,
            // Data-class component methods borrow the property parameter's ID.
            MemberItem::Method(method)
                if self
                    .nodes
                    .get(method.ast_id.0 as usize)
                    .is_none_or(|node| node.kind() == SyntaxKind::KT_CLASS_PARAM) =>
            {
                return;
            }
            MemberItem::Method(method) => (
                method.ast_id,
                method.name.as_str(),
                SymbolKind::Method,
                &method.annotations,
            ),
            MemberItem::Field(field) => (
                field.ast_id,
                field.name.as_str(),
                SymbolKind::Field,
                &field.annotations,
            ),
            MemberItem::Property(property) => (
                property.ast_id,
                property.name.as_str(),
                SymbolKind::Property,
                &property.annotations,
            ),
            MemberItem::Constructor(constructor) => (
                constructor.ast_id,
                class_name,
                SymbolKind::Constructor,
                &constructor.annotations,
            ),
            MemberItem::EnumConstant(constant) => {
                for inner in constant.body_members.iter() {
                    self.member(inner, constant.name.as_str(), &mut children);
                }
                (
                    constant.ast_id,
                    constant.name.as_str(),
                    SymbolKind::EnumConstant,
                    &constant.annotations,
                )
            }
            MemberItem::Nested(class) => return self.class(class, out),
            MemberItem::TypeAlias(alias) => (
                alias.ast_id,
                alias.name.as_str(),
                SymbolKind::TypeAlias,
                &alias.annotations,
            ),
        };
        out.extend(self.symbol(id, name, kind, annotations, children));
    }
}

/// Whether the outline marks a declaration with these annotations as
/// deprecated.
fn deprecated(annotations: &[Annotation]) -> bool {
    annotations.iter().any(|a| a.simple_name_is("Deprecated"))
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

/// The range that names the declaration `node` of `kind`, called `name`: its
/// own name; every segment of a module's; the `object` of an unnamed
/// companion; and the `constructor` of a Kotlin constructor, or its class's
/// name where it writes none, as go to definition selects it.
fn selection_range(node: &SyntaxNode, name: &str, kind: SymbolKind) -> Option<TextRange> {
    let keyword = |text: &str| {
        node.children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|token| token.text() == text)
    };
    let token = match kind {
        SymbolKind::Module => {
            return node
                .children()
                .filter(|child| child.kind() == SyntaxKind::NAME_REF)
                .filter_map(|segment| crate::navigation::name_of(&segment))
                .map(|segment| segment.text_range())
                .reduce(TextRange::cover);
        }
        SymbolKind::Constructor => match node.kind() {
            SyntaxKind::KT_SECONDARY_CONSTRUCTOR => keyword("constructor"),
            SyntaxKind::KT_PRIMARY_CONSTRUCTOR => {
                keyword("constructor").or_else(|| crate::navigation::header_name(&node.parent()?))
            }
            _ => crate::navigation::header_name(node),
        },
        SymbolKind::Object => name_token(node, name).or_else(|| keyword("object")),
        _ => name_token(node, name),
    };
    token.map(|token| token.text_range())
}

/// The identifier that names declaration `node` as `name`, never a type, an
/// annotation or a parameter that is spelled the same. The declarators of a
/// Java field share its node, and each has a name of its own.
pub fn name_token(node: &SyntaxNode, name: &str) -> Option<SyntaxToken> {
    let named = |node: &SyntaxNode| {
        crate::navigation::header_name(node).filter(|token| crate::navigation::names(token, name))
    };
    if node.kind() == SyntaxKind::FIELD_DECL {
        return node
            .children()
            .filter(|child| child.kind() == SyntaxKind::DECLARATOR)
            .find_map(|declarator| named(&declarator));
    }
    named(node)
}

/// The names in `document` that denote what the name at `offset` denotes,
/// as find references counts them (ADR-0463), with its declaration when
/// this file holds it; where no name resolves, and in a library document,
/// whose body isn't analyzed, every identifier with the same text, the
/// syntax tree's answer to document highlight (REQ-8802).
pub fn highlights(
    db: &VlieDatabase,
    document: &SyntaxDocument,
    offset: TextSize,
) -> Vec<TextRange> {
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
fn resolved_highlights(
    db: &VlieDatabase,
    file: SourceFile,
    offset: TextSize,
) -> Option<Vec<TextRange>> {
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

mod folding;
mod labels;
mod selection;

pub use folding::{FoldKind, FoldingRange, folding_ranges};
pub use labels::linked_label_ranges;
pub use selection::selection_ranges;

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_core::Language;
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

    /// The name each declaration of `text` is selected by, and what follows
    /// it, in outline order.
    fn selected(path: &str, language: Language, text: &str) -> Vec<(String, String)> {
        let mut db = TestDb::new();
        let file = SyntaxDocument::File(db.add_file_at(path, text, language).0);
        let mut out = Vec::new();
        let mut rest = document_symbols(db.db(), &file);
        rest.reverse();
        while let Some(symbol) = rest.pop() {
            let after = &text[usize::from(symbol.selection_range.end())..];
            let shown = text[symbol.selection_range].to_owned();
            assert!(symbol.range.contains_range(symbol.selection_range));
            out.push((shown, after.chars().take(2).collect()));
            rest.extend(symbol.children.into_iter().rev());
        }
        out
    }

    fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
        let owned = |&(a, b): &(&str, &str)| (a.to_owned(), b.to_owned());
        expected.iter().map(owned).collect()
    }

    /// A declaration is selected by its own name, never by a type, an
    /// annotation or a type parameter of the same name before it.
    #[test]
    fn a_declaration_is_selected_by_its_own_name() {
        assert_eq!(
            selected(
                "A.java",
                Language::Java,
                "class A { @A A A; <T> T T() { return null; } A a, b = a; @B B() {} }"
            ),
            pairs(&[
                ("A", " {"),
                ("A", "; "),
                ("T", "()"),
                ("a", ", "),
                ("b", " ="),
                ("B", "()")
            ])
        );
        assert_eq!(
            selected(
                "a.kt",
                Language::Kotlin,
                "class K { @F fun F(): F = 1\n fun S.S() {}\n val I.I get() = 1 }"
            ),
            pairs(&[("K", " {"), ("F", "()"), ("S", "()"), ("I", " g")])
        );
    }

    /// A module is selected by its whole name, and a Kotlin constructor by
    /// its keyword, or by the class's name when it writes none.
    #[test]
    fn a_module_and_a_kotlin_constructor_have_a_name() {
        assert_eq!(
            selected(
                "module-info.java",
                Language::Java,
                "@Deprecated open module a.b { requires c; }"
            ),
            pairs(&[("a.b", " {")])
        );
        assert_eq!(
            selected(
                "a.kt",
                Language::Kotlin,
                "class A(val n: Int) { constructor(a: A) : this(1) }\n\
                 class B private constructor(b: B)"
            ),
            pairs(&[
                ("A", "(v"),
                ("A", "(v"),
                ("n", ": "),
                ("constructor", "(a"),
                ("B", " p"),
                ("constructor", "(b"),
            ])
        );
    }

    /// A declaration whose name isn't written yet has nothing to show, so
    /// the ones inside it stand in its place and every name is non-empty.
    #[test]
    fn a_declaration_without_a_name_is_not_listed() {
        let names = |path: &str, language, text: &str| {
            let mut db = TestDb::new();
            let file = SyntaxDocument::File(db.add_file_at(path, text, language).0);
            document_symbols(db.db(), &file)
                .into_iter()
                .map(|s| (s.name.to_string(), s.children.len()))
                .collect::<Vec<_>>()
        };
        let own = |list: &[(&str, usize)]| {
            let owned = |&(name, n): &(&str, usize)| (name.to_owned(), n);
            list.iter().map(owned).collect::<Vec<_>>()
        };
        assert_eq!(
            names(
                "A.java",
                Language::Java,
                "class { int x; class { int y; } }\nclass B { void () {} int z; }"
            ),
            own(&[("x", 0), ("y", 0), ("B", 1)])
        );
        assert_eq!(
            names(
                "a.kt",
                Language::Kotlin,
                "class { val x = 1 }\nval = 1\nclass C { companion object }"
            ),
            own(&[("x", 0), ("C", 1)])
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
        // An escape sequence of a string literal ends the address.
        let escaped: Vec<&str> = urls(r"at http://x.org/a\nor https://y.org\t")
            .into_iter()
            .map(|(_, u)| u)
            .collect();
        assert_eq!(escaped, ["http://x.org/a", "https://y.org"]);
        assert_eq!(urls("http http:/ httpshttp://a.b"), [(17, "http://a.b")]);
    }
}
