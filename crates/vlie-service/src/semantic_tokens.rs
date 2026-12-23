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
use vlie_common::SyntaxKind;
use vlie_def::{DeclKind, MemberDeclKind, Modifiers};
use vlie_hir::DefKind;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{AvailabilityLevel, Db, DeclOrigin};

use crate::document::SyntaxDocument;
use crate::navigation::type_decl;
use crate::references::{ReferenceKind, file_references};
use crate::structure::SymbolKind;
use crate::workspace_symbols::file_symbols;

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
    /// A `val`, a `final` field or a constant.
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

/// The semantic tokens of `document`, in source order and never
/// overlapping. A library document's body isn't analyzed, so it gets the
/// lexical tokens and its outline's declarations (ADR-0458).
pub fn semantic_tokens(db: &dyn Db, document: &SyntaxDocument) -> Vec<SemanticToken> {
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
        if let Some((kind, modifiers)) = lexical(&token) {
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
        return sorted(tokens);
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
            return sorted(tokens);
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
        return sorted(tokens);
    }
    let index = file_references(db, file);
    for (symbol, references) in index.iter() {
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
    sorted(tokens)
}

fn sorted(tokens: FxHashMap<TextRange, SemanticToken>) -> Vec<SemanticToken> {
    let mut out: Vec<SemanticToken> = tokens.into_values().collect();
    out.sort_by_key(|t| (t.range.start(), t.range.end()));
    // Ranges come from tokens and names, so they never overlap; a token
    // whose range holds another's is a lexical token a name refined.
    out.dedup_by(|later, earlier| earlier.range.contains_range(later.range));
    out
}

/// The class the syntax tree alone gives `token`.
fn lexical(token: &SyntaxToken) -> Option<(TokenType, u32)> {
    let kind = token.kind();
    match kind {
        SyntaxKind::LINE_COMMENT | SyntaxKind::BLOCK_COMMENT => Some((TokenType::Comment, 0)),
        SyntaxKind::DOC_COMMENT => Some((TokenType::Comment, modifier::DOCUMENTATION)),
        SyntaxKind::INT_LITERAL
        | SyntaxKind::LONG_LITERAL
        | SyntaxKind::UINT_LITERAL
        | SyntaxKind::ULONG_LITERAL
        | SyntaxKind::FLOAT_LITERAL
        | SyntaxKind::DOUBLE_LITERAL
        | SyntaxKind::BIG_INT_LITERAL
        | SyntaxKind::BIG_DEC_LITERAL => Some((TokenType::Number, 0)),
        SyntaxKind::BOOL_LITERAL | SyntaxKind::NULL_LITERAL => Some((TokenType::Keyword, 0)),
        SyntaxKind::STRING_LITERAL
        | SyntaxKind::CHAR_LITERAL
        | SyntaxKind::STRING_TEMPLATE_START
        | SyntaxKind::STRING_TEMPLATE_PART
        | SyntaxKind::STRING_TEMPLATE_END => Some((TokenType::String, 0)),
        _ if kind.is_literal() => Some((TokenType::String, 0)),
        _ if kind.is_keyword() => Some((TokenType::Keyword, 0)),
        SyntaxKind::IDENT => identifier(token),
        _ if token.text() == "@" && in_annotation(token) => Some((TokenType::Decorator, 0)),
        // The `@` of a Kotlin label, `loop@` or `break@loop`.
        _ if token.text() == "@"
            && token.parent().is_some_and(|p| {
                matches!(p.kind(), SyntaxKind::KT_LABEL | SyntaxKind::KT_LABELED_EXPR)
            }) =>
        {
            Some((TokenType::Label, 0))
        }
        _ => None,
    }
}

fn in_annotation(token: &SyntaxToken) -> bool {
    token
        .parent_ancestors()
        .any(|n| matches!(n.kind(), SyntaxKind::ANNOTATION | SyntaxKind::KT_ANNOTATION))
}

/// The class an identifier's place in the tree gives it before any
/// resolution.
fn identifier(token: &SyntaxToken) -> Option<(TokenType, u32)> {
    // A name sits in a `NAME` or `NAME_REF` node; what it names is the node
    // above that.
    let mut owner = token.parent()?;
    if matches!(
        owner.kind(),
        SyntaxKind::NAME | SyntaxKind::NAME_REF | SyntaxKind::KT_NAME | SyntaxKind::KT_NAME_REF
    ) {
        owner = owner.parent()?;
    }
    match owner.kind() {
        SyntaxKind::LABELED_STMT
        | SyntaxKind::BREAK_STMT
        | SyntaxKind::CONTINUE_STMT
        | SyntaxKind::KT_LABEL
        | SyntaxKind::KT_LABELED_EXPR => Some((TokenType::Label, 0)),
        // A Kotlin modifier such as `suspend` or `data` is an identifier in
        // the modifier list.
        SyntaxKind::KT_MODIFIER_LIST => Some((TokenType::Keyword, 0)),
        SyntaxKind::TYPE_PARAM | SyntaxKind::KT_TYPE_PARAM => {
            Some((TokenType::TypeParameter, modifier::DECLARATION))
        }
        // A `for` loop's variable is a read-only local, not a parameter.
        SyntaxKind::KT_PARAM
            if owner
                .parent()
                .is_some_and(|p| p.kind() == SyntaxKind::KT_FOR_STMT) =>
        {
            Some((
                TokenType::Variable,
                modifier::DECLARATION | modifier::READONLY,
            ))
        }
        SyntaxKind::PARAM | SyntaxKind::KT_PARAM | SyntaxKind::KT_LAMBDA_PARAM => {
            Some((TokenType::Parameter, modifier::DECLARATION))
        }
        // A Kotlin local, alone or destructured, is a variable, and a `val`
        // one is read-only (SPC-0320).
        SyntaxKind::KT_PROPERTY_DECL if is_local(&owner) => {
            Some((TokenType::Variable, modifier::DECLARATION | val_bit(&owner)))
        }
        SyntaxKind::KT_DESTRUCTURING_COMPONENT => {
            // A local destructuring declaration, `val (a, b)` or
            // `var (a, b)`, holds the list directly and says whether its
            // names are read-only; in a `for` loop or a lambda they always
            // are.
            let readonly = match owner
                .ancestors()
                .skip(1)
                .find(|n| n.kind() != SyntaxKind::KT_DESTRUCTURING_DECL)
            {
                Some(declaration) if declaration.kind() == SyntaxKind::KT_PROPERTY_DECL => {
                    val_bit(&declaration)
                }
                _ => modifier::READONLY,
            };
            Some((TokenType::Variable, modifier::DECLARATION | readonly))
        }
        SyntaxKind::DECLARATOR => Some((TokenType::Variable, modifier::DECLARATION)),
        _ if in_annotation(token) => Some((TokenType::Decorator, 0)),
        _ if token.parent_ancestors().any(|n| {
            matches!(
                n.kind(),
                SyntaxKind::PACKAGE_DECL | SyntaxKind::KT_PACKAGE_DIRECTIVE
            )
        }) =>
        {
            Some((TokenType::Namespace, 0))
        }
        _ if names_type_parameter(token) => Some((TokenType::TypeParameter, 0)),
        _ => None,
    }
}

/// Whether a Kotlin property declaration is a local: one inside a block,
/// not a class body or the file.
fn is_local(declaration: &SyntaxNode) -> bool {
    declaration
        .ancestors()
        .skip(1)
        .find(|n| {
            matches!(
                n.kind(),
                SyntaxKind::KT_BLOCK | SyntaxKind::KT_CLASS_BODY | SyntaxKind::KT_LAMBDA_EXPR
            )
        })
        .is_some_and(|n| n.kind() != SyntaxKind::KT_CLASS_BODY)
}

/// The `readonly` bit for a declaration written with `val`.
fn val_bit(declaration: &SyntaxNode) -> u32 {
    // The declaration's own keyword comes before anything it nests.
    let is_val = declaration
        .descendants_with_tokens()
        .find(|t| matches!(t.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
        .is_some_and(|t| t.kind() == SyntaxKind::KT_VAL_KW);
    if is_val { modifier::READONLY } else { 0 }
}

/// Whether `token` is a one-segment type reference naming a type parameter
/// of a declaration around it.
fn names_type_parameter(token: &SyntaxToken) -> bool {
    let Some(reference) = token
        .parent_ancestors()
        .find(|n| matches!(n.kind(), SyntaxKind::CLASS_TYPE | SyntaxKind::KT_USER_TYPE))
    else {
        return false;
    };
    let single = crate::navigation::name_segments(&reference).len() == 1;
    single
        && reference.ancestors().any(|declaration| {
            declaration
                .children()
                .filter(|n| {
                    matches!(
                        n.kind(),
                        SyntaxKind::TYPE_PARAM_LIST | SyntaxKind::KT_TYPE_PARAM_LIST
                    )
                })
                .flat_map(|list| list.children())
                .filter_map(|param| crate::navigation::header_name(&param))
                .any(|name| crate::navigation::same_name(&name, token))
        })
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
        } => {
            let body = vlie_hir::function_body(db, *body_owner);
            let ptr = body.source_map.binding_map_back.get(*binding)?.clone()?;
            // A binding in the declaring file's tree, which is `root` for
            // every reference `file_references` holds.
            let node = ptr.to_node(root)?;
            let parameter = matches!(
                node.kind(),
                SyntaxKind::PARAM | SyntaxKind::KT_PARAM | SyntaxKind::KT_LAMBDA_PARAM
            );
            let mut bits = 0;
            if !body.body.bindings[*binding].is_mutable {
                bits |= modifier::READONLY;
            }
            Some((
                if parameter {
                    TokenType::Parameter
                } else {
                    TokenType::Variable
                },
                bits,
            ))
        }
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
        let tokens = |db: &TestDb| semantic_tokens(db.db(), &SyntaxDocument::File(file));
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
        let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file));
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
        let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file));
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
            (TokenType::Variable, 0)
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
        let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file));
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
        let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file));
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
        let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file));
        let val = modifier::DECLARATION | modifier::READONLY;
        assert_eq!(class_at(text, &tokens, "k,", 0), (TokenType::Variable, val));
        assert_eq!(
            class_at(text, &tokens, "a,", 0),
            (TokenType::Variable, modifier::DECLARATION)
        );
    }
}
