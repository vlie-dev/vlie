// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic tokens (SPC-0320): what each name and literal of a file is.
//!
//! The lexical pass classifies keywords, literals, comments, annotations,
//! labels, packages and type parameters from the syntax tree alone, so it
//! answers from the first parse (REQ-1384). The semantic pass classifies
//! every name `file_references` resolved, and every declaration the outline
//! holds, and wins over the lexical class at the same range (REQ-1382). An
//! unresolved name keeps its lexical class, or none (REQ-8809). Last, the
//! names inference narrowed by a smart cast are marked (REQ-9946).

use rowan::{NodeOrToken, TextRange};
use rustc_hash::FxHashMap;
use vlie_common::Language;
use vlie_def::{DeclKind, MemberDeclKind, Modifiers};
use vlie_hir::DefKind;
use vlie_parser::SyntaxNode;
use vlie_parser::positioning::token_at_offset;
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
    "smartCast",
    "mutable",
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
    /// A use of a Kotlin name that a smart cast narrows.
    pub const SMART_CAST: u32 = 1 << 10;
    /// A use of a Kotlin `var` local.
    pub const MUTABLE: u32 = 1 << 11;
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
/// in source order and never overlapping, each one whole even where it
/// starts before `within` or ends after it. Only the part of the file
/// `within` covers is classified, so whether a local is effectively final is
/// worked out only for a local named there. A library document's body isn't
/// analyzed, so it gets the lexical tokens and its outline's declarations
/// (ADR-0458).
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
    // A `$name` entry is one string token that ends in the name, and `sorted`
    // cuts it back only once both are classified. So the passes cover the
    // whole tokens at the edges of `within`, and `sorted` then filters.
    let covered = match within.map(|range| whole_tokens(&root, range)) {
        Some(None) => return Vec::new(),
        covered => covered.flatten(),
    };
    let mut tokens: FxHashMap<TextRange, SemanticToken> = FxHashMap::default();
    lexical_pass(&root, covered, &mut tokens);
    if level == AvailabilityLevel::OpenFilesParsed {
        return sorted(tokens, within);
    }
    let file = match document {
        SyntaxDocument::File(file) => *file,
        SyntaxDocument::Library(_) => {
            let mut outline = crate::structure::document_symbols(db, document);
            while let Some(symbol) = outline.pop() {
                if overlaps(covered, symbol.selection_range) {
                    declare(
                        &mut tokens,
                        symbol.selection_range,
                        symbol.kind,
                        symbol.deprecated,
                    );
                }
                outline.extend(symbol.children);
            }
            return sorted(tokens, within);
        }
    };
    for symbol in file_symbols(db, file).iter() {
        if overlaps(covered, symbol.selection_range) {
            declare(
                &mut tokens,
                symbol.selection_range,
                symbol.kind,
                symbol.deprecated,
            );
        }
    }
    if level == AvailabilityLevel::FullyParsed {
        return sorted(tokens, within);
    }
    let index = file_references(db, file);
    for (symbol, references) in index.iter() {
        let mut references = references
            .iter()
            .filter(|(range, _)| overlaps(covered, *range))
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
            // An operator keeps the class its own token has.
            if use_kind == ReferenceKind::Operator {
                continue;
            }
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
        locals::declarations(db, file, &root, covered, &mut tokens);
    }
    for range in index.smart_casts() {
        // Only the implicit `it` has no token yet: a read-only parameter.
        tokens
            .entry(range)
            .or_insert(SemanticToken {
                range,
                kind: TokenType::Parameter,
                modifiers: modifier::READONLY,
            })
            .modifiers |= modifier::SMART_CAST;
    }
    sorted(tokens, within)
}

/// Whether `range` shares text with `within`; everything does when there is
/// none. Ranges that only touch, or an empty one inside the other, don't.
fn overlaps(within: Option<TextRange>, range: TextRange) -> bool {
    within.is_none_or(|w| w.intersect(range).is_some_and(|both| !both.is_empty()))
}

/// `range` grown to the whole tokens its edges fall in, or `None` when it
/// shares no text with the file.
fn whole_tokens(root: &SyntaxNode, range: TextRange) -> Option<TextRange> {
    let range = range
        .intersect(root.text_range())
        .filter(|r| !r.is_empty())?;
    let first = token_at_offset(root, range.start()).right_biased()?;
    let last = token_at_offset(root, range.end()).left_biased()?;
    Some(first.text_range().cover(last.text_range()))
}

/// Classify from the tree alone each token under `root` that overlaps
/// `within`, entering no subtree that doesn't.
fn lexical_pass(
    root: &SyntaxNode,
    within: Option<TextRange>,
    tokens: &mut FxHashMap<TextRange, SemanticToken>,
) {
    let mut nodes = vec![root.clone()];
    while let Some(node) = nodes.pop() {
        for child in node.children_with_tokens() {
            let range = child.text_range();
            if !overlaps(within, range) {
                continue;
            }
            match child {
                NodeOrToken::Node(child) => nodes.push(child),
                NodeOrToken::Token(token) => {
                    if let Some((kind, modifiers)) = lexical::class(&token) {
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
        }
    }
}

/// Classify the name at `range` as the outline declares it.
fn declare(
    tokens: &mut FxHashMap<TextRange, SemanticToken>,
    range: TextRange,
    symbol: SymbolKind,
    deprecated: bool,
) {
    let (kind, mut modifiers) = symbol_class(symbol);
    if deprecated {
        modifiers |= modifier::DEPRECATED;
    }
    tokens.insert(
        range,
        SemanticToken {
            range,
            kind,
            modifiers: modifiers | modifier::DECLARATION,
        },
    );
}

fn sorted(
    tokens: FxHashMap<TextRange, SemanticToken>,
    within: Option<TextRange>,
) -> Vec<SemanticToken> {
    let mut out: Vec<SemanticToken> = tokens.into_values().collect();
    out.sort_by_key(|t| (t.range.start(), t.range.end()));
    // Ranges come from tokens and names, so they never overlap; a token
    // whose range holds another's is a lexical token a name refined. A
    // short template entry, `$name`, is one string token that ends in the
    // name, so it keeps its prefix.
    out.dedup_by(|later, earlier| {
        if !earlier.range.contains_range(later.range) {
            return false;
        }
        let entry = earlier.kind == TokenType::String
            && earlier.range.start() < later.range.start()
            && earlier.range.end() == later.range.end();
        if entry {
            earlier.range = TextRange::new(earlier.range.start(), later.range.start());
        }
        !entry
    });
    out.retain(|t| overlaps(within, t.range));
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
mod tests;
