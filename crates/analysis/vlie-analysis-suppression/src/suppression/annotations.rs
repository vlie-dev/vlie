// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Suppression annotations of Java and Kotlin: which annotation one is, what
//! it covers, and the names its arguments give (SPC-0240).
//!
//! javac and kotlinc read the resolved annotation type and the constant
//! value of each argument, so a type of the same simple name suppresses
//! nothing, and a constant, an escape or a concatenation names what its
//! value spells.

use rowan::TextRange;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::ast::java::{AnnotatedDeclarations, Annotation};
use vlie_parse_queries::ast::kotlin::{HasParamList, HasParams, KtPropertyDecl};
use vlie_parse_queries::{AstNode, SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, WellKnownAnnotation};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::constant::Constant;

use super::{Suppression, SuppressionSource};
use vlie_analysis_symbols::annotation_syntax::element_values;
use vlie_analysis_symbols::navigation::{
    alias_class, annotation_name, enclosing_class_path, file_bodies, qualified_symbol,
};

/// The suppression annotations of one file, in source order.
pub(super) struct Annotations<'db> {
    db: &'db dyn Db,
    file: SourceFile,
    declarations: AnnotatedDeclarations,
    found: Vec<Found>,
}

/// One suppression annotation whose arguments are still to be evaluated.
struct Found {
    scope: TextRange,
    source: SuppressionSource,
    names: Vec<Argument>,
}

/// One name an annotation lists.
enum Argument {
    /// A string literal that spells its own value.
    Text(SmolStr),
    /// Another expression, whose constant value is the name.
    Computed(TextRange),
}

impl<'db> Annotations<'db> {
    pub(super) fn new(db: &'db dyn Db, file: SourceFile) -> Self {
        Self {
            db,
            file,
            declarations: AnnotatedDeclarations::default(),
            found: Vec::new(),
        }
    }

    /// Read `node`, one node of the file whose tree is `root`.
    pub(super) fn visit(&mut self, root: &SyntaxNode, node: &SyntaxNode) {
        match node.kind() {
            SyntaxKind::ANNOTATION => self.java(node),
            SyntaxKind::KT_ANNOTATION => self.kotlin(root, node),
            kind if is_deprecatable_java_declaration(kind) => self.java_deprecated(node),
            _ => {}
        }
    }

    /// Every annotation that lists a name, with the names' values.
    pub(super) fn finish(self) -> impl Iterator<Item = Suppression> {
        let values = self.computed_values();
        self.found.into_iter().filter_map(move |found| {
            let names: Box<[SmolStr]> = found
                .names
                .into_iter()
                .filter_map(|name| match name {
                    Argument::Text(text) => Some(text),
                    Argument::Computed(range) => values.get(&range).cloned(),
                })
                .collect();
            (!names.is_empty()).then_some(Suppression {
                scope: found.scope,
                names,
                source: found.source,
            })
        })
    }

    /// The string value of every computed argument. Each one is an
    /// expression of a body: the annotations of a declaration, or the body
    /// that makes the annotated local or expression. The bodies are read
    /// once, and only for a file that computes a name.
    fn computed_values(&self) -> FxHashMap<TextRange, SmolStr> {
        let mut values = FxHashMap::default();
        let mut wanted: Vec<TextRange> = self
            .found
            .iter()
            .flat_map(|found| &found.names)
            .filter_map(|name| match name {
                Argument::Text(_) => None,
                Argument::Computed(range) => Some(*range),
            })
            .collect();
        if wanted.is_empty() {
            return values;
        }
        wanted.sort_by_key(|range| range.start());
        let java = self.file.language(self.db) == Language::Java;
        for func in file_bodies(self.db, self.file) {
            let body = vlie_hir_queries::function_body(self.db, func);
            let body_base = vlie_hir_queries::body_base_offset(self.db, func);
            for (expr, ptr) in body.source_map.expr_source_entries() {
                let Some(range) = ptr.as_ref().map(|ptr| ptr.file_range(body_base)) else {
                    continue;
                };
                // Names nest in no other name, so their starts differ.
                let Ok(at) = wanted.binary_search_by_key(&range.start(), |r| r.start()) else {
                    continue;
                };
                if wanted[at] != range {
                    continue;
                }
                let value = if java {
                    vlie_name_resolution::constant::constant_value(self.db, func, expr)
                } else {
                    vlie_name_resolution::constant::kotlin_constant_value(self.db, func, expr)
                };
                if let Some(Constant::String(value)) = value
                    && let Some(text) = value.text().and_then(|text| text.as_str())
                {
                    values.insert(range, SmolStr::new(text));
                }
            }
        }
        values
    }

    /// Which of `candidates` the annotation `node` is. The type its name
    /// resolves to decides, through an import, an import alias and a type
    /// alias. A name that doesn't resolve, as when the classpath lacks the
    /// library, counts by its text.
    fn identify(
        &self,
        node: &SyntaxNode,
        candidates: &[WellKnownAnnotation],
    ) -> Option<WellKnownAnnotation> {
        let segments = annotation_name(node);
        let written: Vec<&str> = segments
            .iter()
            .map(|segment| vlie_parse_queries::identifier_name(segment.text()))
            .collect();
        let (last, qualifier) = written.split_last()?;
        // An alias, which only Kotlin has, can give the type any name.
        let java = node.kind() == SyntaxKind::ANNOTATION;
        if java && !candidates.iter().any(|c| c.simple_name() == *last) {
            return None;
        }
        let enclosing = enclosing_class_path(segments.last()?);
        let resolved =
            match qualified_symbol(self.db, self.file, node.kind(), &segments, &enclosing) {
                Some(DefKind::Type(tid)) => tid,
                // An alias of no class names no annotation, whatever its name.
                Some(DefKind::TypeAlias(alias)) => alias_class(self.db, self.file, alias)?,
                _ => {
                    return candidates.iter().copied().find(|candidate| {
                        candidate.simple_name() == *last
                            && (qualifier.is_empty() || qualifier.join(".") == candidate.package())
                    });
                }
            };
        let name = resolved.fqn(self.db);
        candidates
            .iter()
            .copied()
            .find(|&candidate| name.is_annotation(candidate))
    }

    /// `@SuppressWarnings("a")` / `@SuppressLint("a")` (or array forms) on a
    /// Java declaration covers the declaration it annotates.
    fn java(&mut self, annotation: &SyntaxNode) {
        let source = match self.identify(
            annotation,
            &[
                WellKnownAnnotation::SuppressWarnings,
                WellKnownAnnotation::AndroidSuppressLint,
            ],
        ) {
            Some(WellKnownAnnotation::SuppressWarnings) => SuppressionSource::Java,
            Some(WellKnownAnnotation::AndroidSuppressLint) => SuppressionSource::AndroidLint,
            _ => return,
        };
        let Some(target) =
            Annotation::cast(annotation.clone()).and_then(|a| self.declarations.annotated_by(&a))
        else {
            return;
        };
        self.found.push(Found {
            scope: target.text_range(),
            source,
            names: java_arguments(annotation),
        });
    }

    /// A deprecated Java declaration covers itself for `deprecation`, as
    /// javac's `Lint.augment` drops that category inside a symbol it marks
    /// deprecated, whether by `@Deprecated` or by a doc comment's
    /// `@deprecated` tag, so a deprecated method's `@Deprecated` parameter or
    /// a call it makes to another deprecated method is no warning.
    fn java_deprecated(&mut self, decl: &SyntaxNode) {
        let annotated = vlie_parse_queries::ast::java::modifier_annotations(decl).any(|a| {
            self.identify(a.syntax(), &[WellKnownAnnotation::JavaDeprecated])
                .is_some()
        });
        if annotated || vlie_parse_queries::doc_comment::deprecated_by_doc_comment(decl) {
            self.found.push(Found {
                scope: decl.text_range(),
                source: SuppressionSource::Java,
                names: vec![Argument::Text(SmolStr::new_static("deprecation"))],
            });
        }
    }

    /// Each `@Suppress` or `@SuppressLint` entry of a Kotlin annotation.
    fn kotlin(&mut self, root: &SyntaxNode, annotation: &SyntaxNode) {
        let Some(scope) = kotlin_scope(root, annotation) else {
            return;
        };
        for entry in annotation
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION_ENTRY)
        {
            let names = kotlin_arguments(&entry);
            // Most annotations list no string, and need no resolution.
            if names.is_empty() {
                continue;
            }
            let source = match self.identify(
                &entry,
                &[
                    WellKnownAnnotation::Suppress,
                    WellKnownAnnotation::AndroidSuppressLint,
                ],
            ) {
                Some(WellKnownAnnotation::Suppress) => SuppressionSource::Kotlin,
                Some(WellKnownAnnotation::AndroidSuppressLint) => SuppressionSource::AndroidLint,
                _ => continue,
            };
            self.found.push(Found {
                scope,
                source,
                names,
            });
        }
    }
}

/// The names a Java annotation's elements list: each element's value, or
/// each value in its braces.
fn java_arguments(annotation: &SyntaxNode) -> Vec<Argument> {
    element_values(annotation)
        .into_iter()
        .flat_map(|element| element.values)
        .map(|mut value| {
            while value.kind() == SyntaxKind::PAREN_EXPR
                && let Some(inner) = value.first_child()
            {
                value = inner;
            }
            java_literal(&value)
                .map_or_else(|| Argument::Computed(value.text_range()), Argument::Text)
        })
        .collect()
}

/// The text of a Java string literal that has no escape.
fn java_literal(value: &SyntaxNode) -> Option<SmolStr> {
    let mut tokens = value
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia());
    let token = tokens
        .next()
        .filter(|token| token.kind() == SyntaxKind::STRING_LITERAL)?;
    let text = token.text().strip_prefix('"')?.strip_suffix('"')?;
    (tokens.next().is_none() && !text.contains('\\')).then(|| SmolStr::new(text))
}

/// The names a Kotlin annotation entry's arguments list. An array literal,
/// an `arrayOf` call and a spread of either list each of their elements.
fn kotlin_arguments(entry: &SyntaxNode) -> Vec<Argument> {
    let mut pending: Vec<SyntaxNode> = value_arguments(entry).collect();
    pending.reverse();
    let mut names = Vec::new();
    while let Some(value) = pending.pop() {
        let nested: Vec<SyntaxNode> = match value.kind() {
            SyntaxKind::KT_PAREN_EXPR
            | SyntaxKind::KT_SPREAD_EXPR
            | SyntaxKind::KT_COLLECTION_LITERAL_EXPR => value.children().collect(),
            SyntaxKind::KT_CALL_EXPR if calls_array_of(&value) => value_arguments(&value).collect(),
            SyntaxKind::KT_STRING_TEMPLATE_EXPR => {
                names.push(
                    kotlin_literal(&value)
                        .map_or_else(|| Argument::Computed(value.text_range()), Argument::Text),
                );
                continue;
            }
            _ => {
                names.push(Argument::Computed(value.text_range()));
                continue;
            }
        };
        pending.extend(nested.into_iter().rev());
    }
    names
}

/// Whether the Kotlin call `call` is one of `kotlin.arrayOf`, by its simple or
/// its qualified name. A call of another function is no constant, so kotlinc
/// rejects it as an annotation argument.
fn calls_array_of(call: &SyntaxNode) -> bool {
    let has_arguments = |call: &SyntaxNode| {
        call.children()
            .any(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
    };
    // `arrayOf<String>(…)` keeps its type arguments in a call of their own.
    let callee = call.first_child().and_then(|callee| {
        if callee.kind() == SyntaxKind::KT_CALL_EXPR && !has_arguments(&callee) {
            callee.first_child()
        } else {
            Some(callee)
        }
    });
    let names: Vec<SyntaxToken> = callee
        .iter()
        .flat_map(SyntaxNode::descendants)
        .filter(|n| n.kind() == SyntaxKind::KT_NAME_REF)
        .flat_map(|name| name.children_with_tokens())
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .collect();
    let names: Vec<&str> = names
        .iter()
        .map(|name| vlie_parse_queries::identifier_name(name.text()))
        .collect();
    matches!(names[..], ["arrayOf"] | ["kotlin", "arrayOf"])
}

/// The value of each argument of `node`'s value argument list.
fn value_arguments(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
        .filter_map(|argument| argument.last_child())
}

/// The text of a Kotlin string that has no escape and no interpolation.
fn kotlin_literal(template: &SyntaxNode) -> Option<SmolStr> {
    let mut text = String::new();
    for element in template.children_with_tokens() {
        let token = element.into_token()?;
        match token.kind() {
            SyntaxKind::STRING_TEMPLATE_START | SyntaxKind::STRING_TEMPLATE_END => {}
            SyntaxKind::STRING_TEMPLATE_PART if !token.text().contains('\\') => {
                text.push_str(token.text());
            }
            _ => return None,
        }
    }
    Some(SmolStr::new(text))
}

/// Whether a Java declaration of `kind` can be deprecated so that uses see it
/// (javac's `Symbol.isDeprecatableViaAnnotation`): a type, a method, a
/// constructor, a field or an enum constant, and no local variable,
/// parameter or package.
fn is_deprecatable_java_declaration(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::METHOD_DECL
            | SyntaxKind::CONSTRUCTOR_DECL
            | SyntaxKind::FIELD_DECL
            | SyntaxKind::ENUM_CONSTANT
    )
}

/// Selects the CST node covered by a Kotlin annotation.
fn kotlin_scope(root: &SyntaxNode, annotation: &SyntaxNode) -> Option<TextRange> {
    let parent = annotation.parent()?;
    let mut tokens = annotation
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia());
    let target = tokens.nth(1).filter(|token| {
        token.kind() == SyntaxKind::IDENT
            && tokens
                .next()
                .is_some_and(|colon| colon.kind() == SyntaxKind::COLON)
    });

    match target.as_ref().map(SyntaxToken::text) {
        Some("file") if parent == *root => Some(root.text_range()),
        Some(target) if parent.kind() == SyntaxKind::KT_MODIFIER_LIST => {
            let declaration = parent.parent()?;
            // Kotlin permits `@param:` on primary constructor parameters.
            if target == "param"
                && matches!(
                    declaration.kind(),
                    SyntaxKind::KT_CLASS_PARAM | SyntaxKind::KT_PARAM
                )
                && declaration
                    .parent()
                    .and_then(|list| list.parent())
                    .is_some_and(|owner| owner.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
            {
                return Some(declaration.text_range());
            }
            let property = KtPropertyDecl::cast(declaration)?;
            match target {
                "get" => property
                    .getters()
                    .next()
                    .map(|getter| getter.syntax().text_range()),
                "set" => property
                    .setters()
                    .next()
                    .map(|setter| setter.syntax().text_range()),
                "setparam" => {
                    let params = property.setters().next()?.param_list()?;
                    params
                        .params()
                        .next()
                        .map(|param| param.syntax().text_range())
                }
                "property" => Some(property.syntax().text_range()),
                _ => None,
            }
        }
        None => match parent.kind() {
            SyntaxKind::KT_MODIFIER_LIST => parent.parent().map(|decl| decl.text_range()),
            SyntaxKind::KT_ANNOTATED_EXPR => Some(parent.text_range()),
            _ => None,
        },
        Some(_) => None,
    }
}
