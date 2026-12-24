// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic tokens (SPC-0320): what each name and literal of a file is.
//!
//! The lexical pass classifies keywords, literals, comments, annotations,
//! labels, packages and type parameters from the syntax tree alone, so it
//! answers from the first parse (REQ-1384). The semantic pass classifies
//! every name `file_references` resolved, and every declaration the outline
//! holds, and wins over the lexical class at the same range (REQ-1382). An
//! unresolved name keeps its lexical class, or none (REQ-8809).

use rowan::TextRange;
use rustc_hash::FxHashMap;
use vlie_common::Language;
use vlie_def::{DeclKind, MemberDeclKind, Modifiers};
use vlie_hir::DefKind;
use vlie_parser::SyntaxNode;
use vlie_salsa::{AvailabilityLevel, Db, DeclOrigin};

use crate::document::SyntaxDocument;
use crate::navigation::type_decl;
use crate::references::{ReferenceKind, file_references};
use crate::structure::SymbolKind;
use crate::workspace_symbols::file_symbols;

mod lexical;
mod locals;

/// A token type, in the legend's order.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum TokenType {
    /// A package name.
    Namespace,
    /// A type of no more specific kind.
    Type,
    /// A class.
    Class,
    /// An enum class.
    Enum,
    /// An interface.
    Interface,
    /// A type parameter.
    TypeParameter,
    /// A parameter.
    Parameter,
    /// A local variable.
    Variable,
    /// A field or a Kotlin property.
    Property,
    /// An enum constant.
    EnumMember,
    /// A top-level function.
    Function,
    /// A method.
    Method,
    /// A keyword, a contextual one included.
    Keyword,
    /// A comment.
    Comment,
    /// A string or character literal.
    String,
    /// A numeric literal.
    Number,
    /// An operator.
    Operator,
    /// An annotation.
    Decorator,
    /// A statement label.
    Label,
}

/// The token type names, in the legend's order.
pub const TOKEN_TYPES: &[&str] = &[
    "namespace",
    "type",
    "class",
    "enum",
    "interface",
    "typeParameter",
    "parameter",
    "variable",
    "property",
    "enumMember",
    "function",
    "method",
    "keyword",
    "comment",
    "string",
    "number",
    "operator",
    "decorator",
    "label",
];

/// The token modifier names, in bit order.
pub const TOKEN_MODIFIERS: &[&str] = &[
    "declaration",
    "definition",
    "readonly",
    "static",
    "deprecated",
    "abstract",
    "async",
    "modification",
    "documentation",
    "defaultLibrary",
];

/// The modifier bits.
pub mod modifier {
    /// At the declaration.
    pub const DECLARATION: u32 = 1 << 0;
    /// A `val`, a `final` field, a constant, or a Java local or parameter
    /// that is final or effectively final.
    pub const READONLY: u32 = 1 << 2;
    /// A static member or a companion member.
    pub const STATIC: u32 = 1 << 3;
    /// Annotated `@Deprecated`.
    pub const DEPRECATED: u32 = 1 << 4;
    /// An abstract type or member.
    pub const ABSTRACT: u32 = 1 << 5;
    /// A Kotlin `suspend` function.
    pub const ASYNC: u32 = 1 << 6;
    /// A write to the symbol.
    pub const MODIFICATION: u32 = 1 << 7;
    /// A doc comment.
    pub const DOCUMENTATION: u32 = 1 << 8;
    /// A declaration in the JDK or the Kotlin standard library.
    pub const DEFAULT_LIBRARY: u32 = 1 << 9;
}

/// One classified range.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SemanticToken {
    /// The range, which may span lines for a block comment or a text
    /// block.
    pub range: TextRange,
    /// The token type.
    pub kind: TokenType,
    /// The modifier bits.
    pub modifiers: u32,
}

/// The semantic tokens of `document` that overlap `within`, or all of them,
/// in source order and never overlapping. Whether a local is effectively
/// final is worked out only for a local named there. A library document's body isn't analyzed, so it gets the
/// lexical tokens and its outline's declarations (ADR-0458).
pub fn semantic_tokens(
    db: &dyn Db,
    document: &SyntaxDocument,
    within: Option<TextRange>,
) -> Vec<SemanticToken> {
    let level = db.availability();
    if level == AvailabilityLevel::Lexical {
        return Vec::new();
    }
    let root = document.root(db);
    let mut tokens: FxHashMap<TextRange, SemanticToken> = FxHashMap::default();
    for token in root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
    {
        if let Some((kind, modifiers)) = lexical::class(&token) {
            let range = token.text_range();
            tokens.insert(
                range,
                SemanticToken {
                    range,
                    kind,
                    modifiers,
                },
            );
        }
    }
    if level == AvailabilityLevel::OpenFilesParsed {
        return sorted(tokens, within);
    }
    let file = match document {
        SyntaxDocument::File(file) => *file,
        SyntaxDocument::Library(_) => {
            let mut outline = crate::structure::document_symbols(db, document);
            while let Some(symbol) = outline.pop() {
                let (kind, mut modifiers) = symbol_class(symbol.kind);
                if symbol.deprecated {
                    modifiers |= modifier::DEPRECATED;
                }
                tokens.insert(
                    symbol.selection_range,
                    SemanticToken {
                        range: symbol.selection_range,
                        kind,
                        modifiers: modifiers | modifier::DECLARATION,
                    },
                );
                outline.extend(symbol.children);
            }
            return sorted(tokens, within);
        }
    };
    for symbol in file_symbols(db, file).iter() {
        let (kind, mut modifiers) = symbol_class(symbol.kind);
        if symbol.deprecated {
            modifiers |= modifier::DEPRECATED;
        }
        tokens.insert(
            symbol.selection_range,
            SemanticToken {
                range: symbol.selection_range,
                kind,
                modifiers: modifiers | modifier::DECLARATION,
            },
        );
    }
    if level == AvailabilityLevel::FullyParsed {
        return sorted(tokens, within);
    }
    let index = file_references(db, file);
    for (symbol, references) in index.iter() {
        let mut references = references
            .iter()
            .filter(|(range, _)| overlaps(within, *range))
            .peekable();
        // A symbol nothing names here isn't classified.
        if references.peek().is_none() {
            continue;
        }
        let Some((kind, modifiers)) =
            def_class(db, crate::navigation::symbol_view(db, file), symbol, &root)
        else {
            continue;
        };
        for &(range, use_kind) in references {
            let mut modifiers = modifiers;
            if use_kind == ReferenceKind::Write {
                modifiers |= modifier::MODIFICATION;
            }
            // A declaration's own class, from the outline, keeps its
            // `declaration` bit.
            let declared = tokens
                .get(&range)
                .is_some_and(|t| t.modifiers & modifier::DECLARATION != 0);
            if !declared {
                tokens.insert(
                    range,
                    SemanticToken {
                        range,
                        kind,
                        modifiers,
                    },
                );
            }
        }
    }
    if file.language(db) == Language::Java {
        locals::declarations(db, file, &root, within, &mut tokens);
    }
    sorted(tokens, within)
}

/// Whether `range` overlaps `within`; everything does when there is none.
fn overlaps(within: Option<TextRange>, range: TextRange) -> bool {
    within.is_none_or(|w| w.intersect(range).is_some_and(|both| !both.is_empty()))
}

fn sorted(
    tokens: FxHashMap<TextRange, SemanticToken>,
    within: Option<TextRange>,
) -> Vec<SemanticToken> {
    let mut out: Vec<SemanticToken> = tokens
        .into_values()
        .filter(|t| overlaps(within, t.range))
        .collect();
    out.sort_by_key(|t| (t.range.start(), t.range.end()));
    // Ranges come from tokens and names, so they never overlap; a token
    // whose range holds another's is a lexical token a name refined.
    out.dedup_by(|later, earlier| earlier.range.contains_range(later.range));
    out
}

/// The class of a declaration from the outline.
fn symbol_class(kind: SymbolKind) -> (TokenType, u32) {
    match kind {
        SymbolKind::Class | SymbolKind::Record => (TokenType::Class, 0),
        SymbolKind::Interface => (TokenType::Interface, 0),
        SymbolKind::Enum => (TokenType::Enum, 0),
        SymbolKind::Annotation => (TokenType::Decorator, 0),
        SymbolKind::Object => (TokenType::Class, modifier::STATIC),
        SymbolKind::Method | SymbolKind::Constructor => (TokenType::Method, 0),
        SymbolKind::Field | SymbolKind::Property => (TokenType::Property, 0),
        SymbolKind::EnumConstant => (TokenType::EnumMember, modifier::READONLY | modifier::STATIC),
        SymbolKind::Function => (TokenType::Function, 0),
        SymbolKind::TypeAlias => (TokenType::Type, 0),
        SymbolKind::Module => (TokenType::Namespace, 0),
    }
}

/// The class of a resolved symbol, with the modifiers its declaration
/// carries, a library member's in the copy `view` reads, whose members its
/// index counts.
fn def_class<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    root: &SyntaxNode,
) -> Option<(TokenType, u32)> {
    match symbol {
        DefKind::Type(tid) => {
            let decl = type_decl(db, view, *tid);
            let modifiers = decl.modifiers(db);
            let mut bits = library_bit(db, &tid.origin(db), &tid.fqn(db).package);
            if modifiers.contains(Modifiers::ABSTRACT) || modifiers.is_sealed() {
                bits |= modifier::ABSTRACT;
            }
            let kind = match decl.kind(db) {
                DeclKind::Interface | DeclKind::FunInterface => TokenType::Interface,
                DeclKind::Enum => TokenType::Enum,
                DeclKind::AnnotationDecl => TokenType::Decorator,
                DeclKind::Object | DeclKind::CompanionObject => {
                    bits |= modifier::STATIC;
                    TokenType::Class
                }
                DeclKind::TypeAlias => TokenType::Type,
                DeclKind::Class | DeclKind::Record | DeclKind::ValueClass | DeclKind::Error => {
                    TokenType::Class
                }
            };
            Some((kind, bits))
        }
        DefKind::Function(member)
        | DefKind::Field(member)
        | DefKind::Property(member)
        | DefKind::Constructor(member) => {
            let decl = type_decl(db, view, member.owner);
            let found = decl.member(db, member.index)?;
            let mut bits = library_bit(db, &member.owner.origin(db), &member.owner.fqn(db).package);
            if found.modifiers.contains(Modifiers::STATIC)
                || matches!(decl.kind(db), DeclKind::CompanionObject | DeclKind::Object)
            {
                bits |= modifier::STATIC;
            }
            if found.modifiers.contains(Modifiers::ABSTRACT) {
                bits |= modifier::ABSTRACT;
            }
            if found
                .annotations
                .iter()
                .any(|a| a.simple_name_is("Deprecated"))
            {
                bits |= modifier::DEPRECATED;
            }
            let kind = match found.kind {
                MemberDeclKind::Method { .. } => {
                    if found.modifiers.contains(Modifiers::SUSPEND) {
                        bits |= modifier::ASYNC;
                    }
                    if decl.is_kotlin_file_facade(db) {
                        TokenType::Function
                    } else {
                        TokenType::Method
                    }
                }
                MemberDeclKind::Constructor { .. } => TokenType::Class,
                MemberDeclKind::EnumConstant { .. } => {
                    bits |= modifier::READONLY | modifier::STATIC;
                    TokenType::EnumMember
                }
                MemberDeclKind::Field { is_const, .. } => {
                    if is_const || found.modifiers.contains(Modifiers::FINAL) {
                        bits |= modifier::READONLY;
                    }
                    TokenType::Property
                }
                MemberDeclKind::Property { is_var, .. } => {
                    if !is_var {
                        bits |= modifier::READONLY;
                    }
                    TokenType::Property
                }
            };
            Some((kind, bits))
        }
        DefKind::Local {
            body_owner,
            binding,
        } => locals::class(db, *body_owner, *binding, root),
        DefKind::TypeParam { .. } => Some((TokenType::TypeParameter, 0)),
        DefKind::Package(_) => Some((TokenType::Namespace, 0)),
    }
}

/// The `defaultLibrary` bit for a declaration of the JDK or the Kotlin
/// standard library, which a class file in `java.`, `javax.` or `kotlin.`
/// declares.
fn library_bit(db: &dyn Db, origin: &DeclOrigin, package: &str) -> u32 {
    let _ = db;
    let library = !matches!(origin, DeclOrigin::Source(_))
        && ["java.", "javax.", "kotlin."]
            .iter()
            .any(|p| package.starts_with(p) || package == p.trim_end_matches('.'));
    if library {
        modifier::DEFAULT_LIBRARY
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use rowan::TextSize;
    use vlie_salsa::TestDb;

    use super::*;

    fn classes(text: &str, tokens: &[SemanticToken]) -> Vec<(String, TokenType, u32)> {
        tokens
            .iter()
            .map(|t| (text[t.range].to_owned(), t.kind, t.modifiers))
            .collect()
    }

    fn class_at(
        text: &str,
        tokens: &[SemanticToken],
        needle: &str,
        nth: usize,
    ) -> (TokenType, u32) {
        let start = TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32);
        let token = tokens
            .iter()
            .find(|t| t.range.start() == start)
            .unwrap_or_else(|| panic!("no token at {needle:?}: {:?}", classes(text, tokens)));
        (token.kind, token.modifiers)
    }

    #[test]
    fn lexical_tokens_gain_outline_then_references() {
        use AvailabilityLevel::*;
        let text = "class Box { int value; int f() { return value; } }";
        let mut db = TestDb::at_availability(Lexical);
        let file = db.add_java(text).0;
        db.seal_workspace();
        let tokens = |db: &TestDb| semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
        assert!(tokens(&db).is_empty());
        db.set_availability(OpenFilesParsed);
        let lexical = tokens(&db);
        assert_eq!(class_at(text, &lexical, "class", 0).0, TokenType::Keyword);
        assert!(
            classes(text, &lexical)
                .iter()
                .all(|(name, _, _)| name != "Box")
        );
        db.set_availability(FullyParsed);
        let outline = tokens(&db);
        assert_eq!(class_at(text, &outline, "Box", 0).0, TokenType::Class);
        assert_eq!(
            classes(text, &outline)
                .iter()
                .filter(|(name, _, _)| name == "value")
                .count(),
            1
        );
        db.set_availability(FullSemantic);
        assert_eq!(
            class_at(text, &tokens(&db), "value", 1).0,
            TokenType::Property
        );
    }

    /// BUG-0920: an enum's implied `values` and `valueOf` leave its body's
    /// tokens alone, where one token over the whole enum hid them all.
    #[test]
    fn an_enum_keeps_the_tokens_of_its_body() {
        let text = "enum E { ONE; int size() { return 1; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
        assert!(
            tokens.iter().all(|t| !t
                .range
                .contains_range(TextRange::new(0.into(), TextSize::of(text)))),
            "{:?}",
            classes(text, &tokens)
        );
        assert_eq!(
            class_at(text, &tokens, "size", 0),
            (TokenType::Method, modifier::DECLARATION)
        );
    }

    #[test]
    fn names_get_the_class_their_declaration_gives() {
        let text = "package p;\n/** Doc. */\nclass A<T> {\n  static final int MAX = 1;\n  int count;\n  \
                    void run(T item) { int local = MAX; count = local; outer: for (;;) { break outer; } }\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
        assert_eq!(class_at(text, &tokens, "p;", 0), (TokenType::Namespace, 0));
        assert_eq!(
            class_at(text, &tokens, "/**", 0),
            (TokenType::Comment, modifier::DOCUMENTATION)
        );
        assert_eq!(
            class_at(text, &tokens, "A<", 0),
            (TokenType::Class, modifier::DECLARATION)
        );
        assert_eq!(
            class_at(text, &tokens, "T>", 0),
            (TokenType::TypeParameter, modifier::DECLARATION)
        );
        assert_eq!(
            class_at(text, &tokens, "T item", 0),
            (TokenType::TypeParameter, 0)
        );
        assert_eq!(
            class_at(text, &tokens, "MAX;", 0),
            (TokenType::Property, modifier::READONLY | modifier::STATIC)
        );
        assert_eq!(
            class_at(text, &tokens, "count =", 0),
            (TokenType::Property, modifier::MODIFICATION)
        );
        assert_eq!(class_at(text, &tokens, "item", 0).0, TokenType::Parameter);
        assert_eq!(
            class_at(text, &tokens, "local;", 0),
            (TokenType::Variable, modifier::READONLY)
        );
        assert_eq!(class_at(text, &tokens, "outer:", 0), (TokenType::Label, 0));
        assert_eq!(class_at(text, &tokens, "outer;", 0), (TokenType::Label, 0));
        assert_eq!(class_at(text, &tokens, "1;", 0), (TokenType::Number, 0));
        assert_eq!(
            class_at(text, &tokens, "static", 0),
            (TokenType::Keyword, 0)
        );
        // Ranges never overlap.
        let all = classes(text, &tokens);
        for pair in tokens.windows(2) {
            assert!(pair[0].range.end() <= pair[1].range.start(), "{all:?}");
        }
    }

    #[test]
    fn kotlin_modifiers_and_labels_are_classified() {
        let text = "class K { suspend fun go() { loop@ for (i in 0..1) { break@loop } } }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
        assert_eq!(class_at(text, &tokens, "suspend", 0).0, TokenType::Keyword);
        assert_eq!(
            class_at(text, &tokens, "go", 0),
            (TokenType::Method, modifier::DECLARATION)
        );
        assert_eq!(class_at(text, &tokens, "loop@", 0).0, TokenType::Label);
    }

    /// BUG-0925: a Kotlin local is a `variable` at its declaration, a `val`
    /// one `readonly`, whether declared alone, destructured or as a loop
    /// variable (SPC-0320).
    #[test]
    fn kotlin_locals_are_variables_at_their_declaration() {
        let text = "fun go(xs: List<Int>) {\n  val total = 1\n  var count = 0\n  \
                    val (first, second) = Pair(1, 2)\n  for (item in xs) { count += item }\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
        let val = modifier::DECLARATION | modifier::READONLY;
        assert_eq!(
            class_at(text, &tokens, "total", 0),
            (TokenType::Variable, val)
        );
        assert_eq!(
            class_at(text, &tokens, "count", 0),
            (TokenType::Variable, modifier::DECLARATION)
        );
        assert_eq!(
            class_at(text, &tokens, "first", 0),
            (TokenType::Variable, val)
        );
        assert_eq!(class_at(text, &tokens, "item", 0).0, TokenType::Variable);
    }

    /// A destructured name is read-only unless its own declaration is a
    /// `var`; a `for` loop's never takes the keyword of an unrelated
    /// declaration before it.
    #[test]
    fn destructured_names_take_their_own_declarations_keyword() {
        let text = "fun go(m: Map<Int, Int>) {\n  var n = 0\n  for ((k, v) in m) { n += k }\n  \
                    var (a, b) = Pair(1, 2)\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
        let val = modifier::DECLARATION | modifier::READONLY;
        assert_eq!(class_at(text, &tokens, "k,", 0), (TokenType::Variable, val));
        assert_eq!(
            class_at(text, &tokens, "a,", 0),
            (TokenType::Variable, modifier::DECLARATION)
        );
    }

    fn java_tokens(text: &str) -> Vec<SemanticToken> {
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        semantic_tokens(db.db(), &SyntaxDocument::File(file), None)
    }

    /// The `(type, modifiers)` of every token whose text is `name`.
    fn every(text: &str, tokens: &[SemanticToken], name: &str) -> Vec<(TokenType, u32)> {
        tokens
            .iter()
            .filter(|t| &text[t.range] == name)
            .map(|t| (t.kind, t.modifiers))
            .collect()
    }

    #[test]
    fn an_effectively_final_java_local_is_readonly() {
        use TokenType::{Parameter, Variable};
        use modifier::{DECLARATION, MODIFICATION, READONLY};
        let text = "class A {\n  void use(int v) {}\n  void run(int kept, int moved) {\n    \
                    int n = 1; use(n);\n    for (int i = 0; i < 3; i++) use(i);\n    \
                    final int f = 2; use(f);\n    int late; late = 3; use(late);\n    \
                    int a = 1, b = 2; b = a;\n    moved = kept;\n  }\n}";
        let tokens = java_tokens(text);
        let readonly = |kind| vec![(kind, DECLARATION | READONLY), (kind, READONLY)];
        assert_eq!(every(text, &tokens, "n"), readonly(Variable));
        assert_eq!(every(text, &tokens, "f"), readonly(Variable));
        assert_eq!(every(text, &tokens, "a"), readonly(Variable));
        assert_eq!(every(text, &tokens, "kept"), readonly(Parameter));
        assert_eq!(
            every(text, &tokens, "i"),
            [
                (Variable, DECLARATION),
                (Variable, 0),
                (Variable, MODIFICATION),
                (Variable, 0)
            ]
        );
        assert_eq!(
            every(text, &tokens, "b"),
            [(Variable, DECLARATION), (Variable, MODIFICATION)]
        );
        assert_eq!(
            every(text, &tokens, "moved"),
            [(Parameter, DECLARATION), (Parameter, MODIFICATION)]
        );
        // Assigned once after a declaration with no value.
        assert_eq!(
            every(text, &tokens, "late"),
            [
                (Variable, DECLARATION | READONLY),
                (Variable, MODIFICATION | READONLY),
                (Variable, READONLY)
            ]
        );
    }
}
