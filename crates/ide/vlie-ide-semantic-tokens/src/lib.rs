// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic token classification, ranges, and protocol-neutral token
//! legend.
//!
//! Semantic tokens (SPC-0320): what each name and literal of a file is.
//!
//! The lexical pass classifies keywords, literals, comments, annotations,
//! labels, packages and type parameters from the syntax tree alone, so it
//! answers from the first parse (REQ-1384). The semantic pass classifies
//! every name `file_references` resolved, and every declaration the outline
//! holds, and wins over the lexical class at the same range (REQ-1382). An
//! unresolved name keeps its lexical class, or none (REQ-8809). Last, the
//! names inference narrowed by a smart cast, and those whose value may be
//! null, are marked (REQ-9946).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | No semantic token spans a declaration or overlaps another, in a malformed file too. | a pure data structure or algorithm | REQ-1382 | `tests/crates/vlie-ide-tests/tests/it/semantic_tokens_contract.rs::a_token_never_spans_a_declaration` |

#[cfg(test)]
use vlie_test_support as _;

use std::cmp::Ordering;

use rowan::{NodeOrToken, TextRange};
use rustc_hash::FxHashMap;
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::token_at_offset;
use vlie_salsa::{AvailabilityLevel, Db, VlieDatabase};

use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_ide_symbol_queries::references::{ReferenceKind, ValueNullness, file_references};
use vlie_ide_symbol_queries::structure::SymbolKind;
use vlie_ide_symbol_search::workspace_symbols::file_symbols;

mod classes;
mod declarations;
mod lexical;
mod locals;
mod operators;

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
    /// A keyword, or an identifier in a Kotlin modifier list.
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
    "extension",
    "nullable",
    "platformType",
];

/// The modifier bits.
pub mod modifier {
    /// At the declaration.
    pub const DECLARATION: u32 = 1 << 0;
    /// At a declaration that is the definition too: it has its body, value
    /// or storage.
    pub const DEFINITION: u32 = 1 << 1;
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
    /// A Kotlin `var`, or a Java local or parameter that is reassigned.
    pub const MUTABLE: u32 = 1 << 11;
    /// A Kotlin extension function or property.
    pub const EXTENSION: u32 = 1 << 12;
    /// A Kotlin use whose value has a nullable type.
    pub const NULLABLE: u32 = 1 << 13;
    /// A Kotlin use whose value has a Java platform type.
    pub const PLATFORM_TYPE: u32 = 1 << 14;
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
    db: &VlieDatabase,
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
    lexical_pass(db, &root, covered, &mut tokens);
    if level == AvailabilityLevel::OpenFilesParsed {
        return sorted(tokens, within);
    }
    let file = match document {
        SyntaxDocument::File(file) => *file,
        SyntaxDocument::Library(library) => {
            let mut outline = vlie_ide_symbol_queries::structure::document_symbols(db, document);
            while let Some(symbol) = outline.pop() {
                // A Kotlin constructor is selected by its keyword or by its
                // class's name, neither of which is a name of its own.
                let named =
                    symbol.kind != SymbolKind::Constructor || library.language == Language::Java;
                if named && overlaps(covered, symbol.selection_range) {
                    declarations::declare(
                        &mut tokens,
                        &root,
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
    let symbols = file_symbols(db, file);
    let declared = || {
        symbols
            .iter()
            .filter(|symbol| overlaps(covered, symbol.selection_range))
    };
    for symbol in declared() {
        declarations::declare(
            &mut tokens,
            &root,
            symbol.selection_range,
            symbol.kind,
            symbol.deprecated,
        );
    }
    declarations::modifiers(
        db,
        file,
        &root,
        declared().map(|symbol| symbol.selection_range),
        &mut tokens,
    );
    if level == AvailabilityLevel::FullyParsed {
        return sorted(tokens, within);
    }
    let index = file_references(db, file);
    let view = vlie_ide_symbol_queries::navigation::symbol_view(db, file);
    let mut uses: FxHashMap<TextRange, SemanticToken> = FxHashMap::default();
    for (symbol, references) in index.iter() {
        // An operator may be written outside the range its call is recorded
        // at, as a closing bracket is, so `sorted` filters those.
        let mut references = references
            .iter()
            .filter(|(range, kind)| *kind == ReferenceKind::Operator || overlaps(covered, *range))
            .peekable();
        // A symbol nothing names here isn't classified.
        if references.peek().is_none() {
            continue;
        }
        let Some((kind, mut modifiers)) = classes::def_class(db, view, symbol, &root) else {
            continue;
        };
        if let DefKind::TypeAlias(loc) = symbol {
            modifiers |= classes::alias_modifiers(db, file, *loc);
        }
        for &(range, use_kind) in references {
            if use_kind == ReferenceKind::Operator {
                operators::classify(db, view, symbol, &root, range, modifiers, &mut tokens);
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
                let token = SemanticToken {
                    range,
                    kind,
                    modifiers,
                };
                uses.entry(range)
                    .and_modify(|earlier| *earlier = shared(*earlier, token))
                    .or_insert(token);
            }
        }
    }
    tokens.extend(uses);
    locals::declarations(db, file, &root, covered, &mut tokens);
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
    for (range, value) in index.nullness() {
        if let Some(token) = tokens.get_mut(&range) {
            token.modifiers |= match value {
                ValueNullness::Nullable => modifier::NULLABLE,
                ValueNullness::Platform => modifier::PLATFORM_TYPE,
            };
        }
    }
    sorted(tokens, within)
}

/// The token of a name that names two declarations, as an import of a class
/// and a function does: the one whose type comes first in the legend, or,
/// for two of one type, one with the modifiers both have, and a write when
/// either is. The index lists symbols in no fixed order, and this answers the
/// same in any.
fn shared(a: SemanticToken, b: SemanticToken) -> SemanticToken {
    match (a.kind as u32).cmp(&(b.kind as u32)) {
        Ordering::Less => a,
        Ordering::Greater => b,
        Ordering::Equal => SemanticToken {
            modifiers: a.modifiers & b.modifiers
                | (a.modifiers | b.modifiers) & modifier::MODIFICATION,
            ..a
        },
    }
}

/// Whether `range` has text and shares some of it with `within`, if given.
/// Ranges that only touch don't.
fn overlaps(within: Option<TextRange>, range: TextRange) -> bool {
    !range.is_empty()
        && within.is_none_or(|w| w.intersect(range).is_some_and(|both| !both.is_empty()))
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
    db: &dyn Db,
    root: &SyntaxNode,
    within: Option<TextRange>,
    tokens: &mut FxHashMap<TextRange, SemanticToken>,
) {
    let mut nodes = vec![root.clone()];
    while let Some(node) = nodes.pop() {
        db.unwind_if_revision_cancelled();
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

fn sorted(
    tokens: FxHashMap<TextRange, SemanticToken>,
    within: Option<TextRange>,
) -> Vec<SemanticToken> {
    let mut out: Vec<SemanticToken> = tokens.into_values().collect();
    out.sort_by_key(|t| (t.range.start(), t.range.end()));
    // Ranges come from tokens and names, so none crosses another's end; a
    // token whose range holds another's is a lexical token a name refined. A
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
