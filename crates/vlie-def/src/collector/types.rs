// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type reference extraction from Java and Kotlin CST type nodes.

use rowan::NodeOrToken;
use vlie_common::SyntaxKind;
use vlie_parser::ast::{java, kotlin};
use vlie_parser::{AstNode, SyntaxNode, SyntaxToken};
use vlie_types::Nullability;
use vlie_types::mapping::{
    NullabilityAnnotationFamily, classify_nullability_annotation, nullability_annotation_family,
};

use super::{Annotation, ImportItem, Name, PrimitiveType, TypeRef, Variance, WildcardBound};

// ── Java type extraction ─────────────────────────────────────────────────────

/// Extract a `TypeRef` from a Java type node.
/// Handles: PRIMITIVE_TYPE, CLASS_TYPE, ARRAY_TYPE, WILDCARD_TYPE, VAR_TYPE.
///
/// An annotation written on a type (JLS 9.7.4) stays on it, as
/// [`TypeRef::Annotated`]. A declaration's own modifiers hold the ones
/// written before its type.
pub fn java_type_ref(node: &SyntaxNode) -> TypeRef {
    let own = match node.kind() {
        // Each segment of a class type has annotations of its own, and an
        // array type's stand on its element or on its brackets.
        SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE => Vec::new(),
        _ => node
            .children()
            .filter_map(|child| java_annotation_at(&child))
            .collect(),
    };
    annotated(java_unannotated_type(node), own, 0)
}

/// The annotation the syntax node `node` is, if it is one.
fn java_annotation_at(node: &SyntaxNode) -> Option<Annotation> {
    (node.kind() == SyntaxKind::ANNOTATION)
        .then(|| super::java::attr::java_annotation(node))
        .flatten()
}

/// `inner` with `annotations` written on it, or on the class `outward`
/// classes around it, and `inner` itself when there are none.
fn annotated(inner: TypeRef, annotations: Vec<Annotation>, outward: u32) -> TypeRef {
    if annotations.is_empty() {
        return inner;
    }
    TypeRef::Annotated {
        annotations: annotations.into_boxed_slice(),
        outward,
        inner: Box::new(inner),
    }
}

/// The dimensions the brackets, or the `...` of a variable arity parameter,
/// among `syntax` write, the outermost first, each as the annotations before
/// it: `String @A [] @B []` is an `@A` array of `@B` arrays (JLS 9.7.4,
/// 10.2).
pub fn java_dimensions(
    syntax: impl Iterator<Item = NodeOrToken<SyntaxNode, SyntaxToken>>,
) -> Vec<Box<[Annotation]>> {
    let mut dimensions = Vec::new();
    let mut pending = Vec::new();
    for part in syntax {
        match part {
            NodeOrToken::Node(node) => pending.extend(java_annotation_at(&node)),
            NodeOrToken::Token(token) => {
                if matches!(token.kind(), SyntaxKind::L_BRACKET | SyntaxKind::ELLIPSIS) {
                    dimensions.push(std::mem::take(&mut pending).into_boxed_slice());
                }
            }
        }
    }
    dimensions
}

/// `element` in an array of the `dimensions` [`java_dimensions`] gives.
pub fn java_array_of(element: TypeRef, dimensions: &[Box<[Annotation]>]) -> TypeRef {
    dimensions
        .iter()
        .rev()
        .fold(element, |element, annotations| {
            let array = TypeRef::Array {
                element: Box::new(element),
                nullable: Nullability::Unknown,
            };
            annotated(array, annotations.to_vec(), 0)
        })
}

/// The class type an expression-shaped name writes: the qualifier of a class
/// literal or of a method reference, `a.b.Foo`, which the parser reads as a
/// name or a field access. `None` for a node that writes no name.
pub fn java_named_type(node: &SyntaxNode) -> Option<TypeRef> {
    let class = java_class_type(node);
    matches!(class.unannotated(), TypeRef::Named { name, .. } if !name.as_str().is_empty())
        .then_some(class)
}

/// `type_ref` with the dimensions the `DIMENSIONS` child of `node` adds after
/// a declared name: a C-style declarator's (`b[]`) or a method's after its
/// parameter list (`int m()[]`), JLS 8.3, 8.4, 10.2.
pub fn java_trailing_dimensions(type_ref: TypeRef, node: &SyntaxNode) -> TypeRef {
    let dimensions = node
        .children()
        .find(|c| c.kind() == SyntaxKind::DIMENSIONS)
        .into_iter()
        .flat_map(|dimensions| dimensions.children_with_tokens());
    java_array_of(type_ref, &java_dimensions(dimensions))
}

/// The array a parameter's or record component's `...` in `node` makes of the
/// type `element` written before it (JLS 8.4.1), or `None` without one.
pub fn java_variable_arity(element: &TypeRef, node: &SyntaxNode) -> Option<TypeRef> {
    let parts: Vec<_> = node.children_with_tokens().collect();
    let ellipsis = parts
        .iter()
        .position(|part| part.kind() == SyntaxKind::ELLIPSIS)?;
    let after_type = parts
        .iter()
        .position(|part| super::java::class::is_java_type(part.kind()))
        .map_or(ellipsis, |at| at + 1);
    let syntax = parts.get(after_type..=ellipsis)?;
    let dimensions = java_dimensions(syntax.iter().cloned());
    let mut parameter = element.clone();
    wrap_innermost(&mut parameter, &dimensions);
    Some(parameter)
}

/// Makes the innermost element type of `ty` an array of `dimensions`: the
/// `...` of `String @A [] @B ...` stands inside the dimensions written before
/// it, so the parameter is an `@A` array of `@B` arrays.
fn wrap_innermost(ty: &mut TypeRef, dimensions: &[Box<[Annotation]>]) {
    if let TypeRef::Array { element, .. } = ty.unannotated_mut() {
        return wrap_innermost(element, dimensions);
    }
    *ty = java_array_of(std::mem::replace(ty, TypeRef::Error), dimensions);
}

fn java_unannotated_type(node: &SyntaxNode) -> TypeRef {
    match node.kind() {
        SyntaxKind::PRIMITIVE_TYPE => java_primitive(node),
        SyntaxKind::CLASS_TYPE => java_class_type(node),
        SyntaxKind::ARRAY_TYPE => java_array_type(node),
        SyntaxKind::WILDCARD_TYPE => java_wildcard_type(node),
        SyntaxKind::VAR_TYPE => java_var_type(node),
        _ => TypeRef::Error,
    }
}

/// `var` as written: the type name `var`, which [`TypeRef::is_var`] lets the
/// stage that knows the release read as an inferred type instead.
fn java_var_type(node: &SyntaxNode) -> TypeRef {
    let type_args = node
        .children()
        .find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
        .map(|list| java_type_arg_list(&list))
        .unwrap_or_default();
    TypeRef::Named {
        qualifier: Box::new([]),
        name: Name::new("var"),
        type_args: type_args.into_boxed_slice(),
        qualifier_args: Box::default(),
        nullable: Nullability::Unknown,
    }
}

fn java_primitive(node: &SyntaxNode) -> TypeRef {
    // A leading doc comment before a modifier-less declaration (an interface
    // abstract method with no `default`/`public`/etc.) has nowhere else to
    // attach: `MODIFIER_LIST` closes empty (no token bumped), so the
    // comment's trivia lands as a sibling token *inside* this node instead,
    // right before the real keyword token — see `PRIMITIVE_TYPE`'s CST shape
    // for `/** doc */\nboolean isEmpty();`. `node.text()` naively
    // concatenates every token under the node, comment included, so it never
    // matched a primitive name and fell back to `TypeRef::Error` — silently
    // corrupting the return type of any documented, modifier-less interface
    // method with a primitive return type. Read the primitive keyword's own
    // token text instead of the whole node's, skipping past any leading
    // trivia tokens.
    node.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find_map(|t| primitive_from_name(t.text().trim()))
        .map_or(TypeRef::Error, TypeRef::Primitive)
}

/// Map a JVM primitive type keyword (`boolean`, `int`, `void`, …) to its
/// [`PrimitiveType`]. Shared by CST-based extraction ([`java_primitive`])
/// and bytecode-stub type-ref conversion
/// (`decl_provider::stub_type_ref_to_def_type_ref`), which both need the
/// same JVM primitive-name mapping.
pub(crate) fn primitive_from_name(name: &str) -> Option<PrimitiveType> {
    Some(match name {
        "boolean" => PrimitiveType::Boolean,
        "byte" => PrimitiveType::Byte,
        "short" => PrimitiveType::Short,
        "int" => PrimitiveType::Int,
        "long" => PrimitiveType::Long,
        "float" => PrimitiveType::Float,
        "double" => PrimitiveType::Double,
        "char" => PrimitiveType::Char,
        "void" => PrimitiveType::Void,
        _ => return None,
    })
}

/// Extract a `CLASS_TYPE` node into `TypeRef::Named`.
///
/// A `CLASS_TYPE` contains either NAME_REF segments (with optional DOT
/// between them) or — for a simple unqualified name, including a bare
/// generic type-parameter reference like `T` — a direct `IDENT` token with
/// no `NAME_REF` wrapper, plus an optional `TYPE_ARG_LIST`.
fn java_class_type(node: &SyntaxNode) -> TypeRef {
    // Collect the sequence of NAME_REF → segments of a qualified type
    // e.g. `java.util.List<String>` → qualifier=[java,util], name=List, type_args=[String]
    let mut segments: Vec<Name> = Vec::new();
    // The type arguments written after each segment, in step with
    // `segments`: `Outer<String>.Inner<Integer>` gives `Outer` `[String]`
    // and `Inner` `[Integer]`, each class's own.
    let mut segment_args: Vec<Box<[TypeRef]>> = Vec::new();
    // The annotations written before each segment, `[@A]` and `[@B]` in
    // `@A Outer.@B Inner`, and before the one still to come.
    let mut segment_annotations: Vec<Vec<Annotation>> = Vec::new();
    let mut pending: Vec<Annotation> = Vec::new();
    // JSR-308 type-use annotations (`@Nullable String`) are parsed as
    // ANNOTATION nodes directly inside CLASS_TYPE. Classify them by simple
    // name (full FQN resolution via imports is a semantic-layer concern —
    // ItemTree extraction is single-file and parse-only) to decide the
    // unannotated-vs-explicitly-annotated three-state nullability.
    let mut nullable = Nullability::Unknown;

    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) => match n.kind() {
                SyntaxKind::ANNOTATION => {
                    if let Some(n) = classify_type_annotation(&n) {
                        nullable = n;
                    }
                    pending.extend(super::java::attr::java_annotation(&n));
                }
                SyntaxKind::NAME_REF => {
                    if let Some(text) = ident_text(&n) {
                        segments.push(Name::new(text));
                        segment_args.push(Box::default());
                        segment_annotations.push(std::mem::take(&mut pending));
                    }
                }
                SyntaxKind::CLASS_TYPE | SyntaxKind::FIELD_ACCESS_EXPR | SyntaxKind::NAME_EXPR => {
                    // Nested/qualified: `Outer<String>.Inner` is a nested
                    // CLASS_TYPE for `Outer<String>`, whose arguments stay
                    // with `Outer`. Error-recovery paths that relabel a
                    // `FIELD_ACCESS_EXPR` as `CLASS_TYPE` may leave inner
                    // `FIELD_ACCESS_EXPR`/`NAME_EXPR` nodes underneath; recurse
                    // into them so qualifier segments are never dropped.
                    let head = segments.len();
                    let mut qualified = java_class_type(&n);
                    let mut own = Vec::new();
                    while let TypeRef::Annotated {
                        annotations,
                        outward,
                        inner,
                    } = qualified
                    {
                        own.push((outward, annotations));
                        qualified = *inner;
                    }
                    if let TypeRef::Named {
                        name,
                        qualifier,
                        type_args: inner_args,
                        qualifier_args: inner_qualifier_args,
                        ..
                    } = qualified
                    {
                        for (i, q) in qualifier.iter().enumerate() {
                            segments.push(q.clone());
                            segment_args
                                .push(inner_qualifier_args.get(i).cloned().unwrap_or_default());
                        }
                        segments.push(name);
                        segment_args.push(inner_args);
                        segment_annotations.resize_with(segments.len(), Vec::new);
                        segment_annotations[head].append(&mut pending);
                        for (outward, annotations) in own {
                            let at = segments.len() - 1 - outward as usize;
                            segment_annotations[at].extend(annotations);
                        }
                    }
                }
                SyntaxKind::TYPE_ARG_LIST => {
                    if let Some(last) = segment_args.last_mut() {
                        *last = java_type_arg_list(&n).into_boxed_slice();
                    }
                }
                _ => {}
            },
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                // A simple unqualified name (e.g. `String`, or a bare type
                // parameter `T`) has no NAME_REF wrapper — the IDENT is a
                // direct token child of CLASS_TYPE.
                segments.push(Name::new(vlie_parser::identifier_name(t.text())));
                segment_args.push(Box::default());
                segment_annotations.push(std::mem::take(&mut pending));
            }
            NodeOrToken::Token(_) => {}
        }
    }

    let name = segments.pop().unwrap_or_else(|| Name::new(""));
    let type_args = segment_args.pop().unwrap_or_default();
    let qualifier_args = if segment_args.iter().all(|a| a.is_empty()) {
        Box::default()
    } else {
        segment_args.into_boxed_slice()
    };
    let named = TypeRef::Named {
        qualifier: segments.into_boxed_slice(),
        name,
        type_args,
        qualifier_args,
        nullable,
    };
    segment_annotations
        .into_iter()
        .rev()
        .zip(0..)
        .fold(named, |ty, (annotations, outward)| {
            annotated(ty, annotations, outward)
        })
}

/// Classify a JSR-308 type-use `ANNOTATION` node's simple name as asserting
/// `NotNull`/`Nullable`. Returns `None` for unrecognized annotation names
/// (e.g. `@NonNls`), leaving the type's nullability as `Unknown`.
fn classify_type_annotation(node: &SyntaxNode) -> Option<Nullability> {
    // ANNOTATION: AT (NameRef (DOT NameRef)*) ARG_LIST?
    // Take the last name segment (NAME_REF, or bare IDENT) as the simple name.
    let simple_name = node
        .children_with_tokens()
        .filter_map(|c| match c {
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => n
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| t.text().to_owned()),
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => Some(t.text().to_owned()),
            _ => None,
        })
        .last()?;
    classify_annotation_name(&simple_name)
}

/// Apply Java annotations written before the type, once the declaration's
/// array dimensions (including varargs) are known.
pub(super) fn apply_declaration_nullability(
    mut type_ref: TypeRef,
    annotations: &[Annotation],
    declaration: &SyntaxNode,
) -> TypeRef {
    match type_ref.unannotated_mut() {
        TypeRef::Named { nullable, .. } if *nullable == Nullability::Unknown => {
            if let Some(annotation) = annotations
                .iter()
                .find_map(|annotation| classify_annotation_name(annotation.name.as_str()))
            {
                *nullable = annotation;
            }
        }
        TypeRef::Array { element, nullable } => {
            for annotation in annotations {
                if classify_annotation_name(annotation.name.as_str()).is_none() {
                    continue;
                }
                let Some(name) = array_annotation_name(annotation, declaration) else {
                    continue;
                };
                let Some(nullability) = classify_nullability_annotation(&name) else {
                    continue;
                };
                use NullabilityAnnotationFamily::{JSpecify, Jsr305, OrgAnnotations};
                match nullability_annotation_family(&name) {
                    Some(Jsr305) if *nullable == Nullability::Unknown => {
                        *nullable = nullability;
                    }
                    Some(JSpecify | OrgAnnotations) => {
                        // A leading TYPE_USE annotation qualifies the base
                        // element. Dimension annotations appear beside the
                        // dimension (JLS 9.7.4 and 10.1).
                        let mut base = element.as_mut();
                        let base = loop {
                            match base.unannotated_mut() {
                                TypeRef::Array { element, .. } => base = element,
                                base => break base,
                            }
                        };
                        if let TypeRef::Named { nullable, .. } = base
                            && *nullable == Nullability::Unknown
                        {
                            *nullable = nullability;
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    type_ref
}

/// The written or explicitly imported name of an array annotation. On-demand
/// imports require classpath resolution to determine which type they name.
fn array_annotation_name(annotation: &Annotation, declaration: &SyntaxNode) -> Option<String> {
    let name = annotation.name.as_str();
    if let Some(qualifier) = &annotation.qualifier {
        return Some(
            qualifier
                .iter()
                .map(Name::as_str)
                .chain([name])
                .collect::<Vec<_>>()
                .join("."),
        );
    }

    let root = declaration.ancestors().last()?;
    let mut matching_imports = root.children().filter_map(|node| {
        let (ImportItem::Named { path, .. }, _) = super::java::import_decl(&node)? else {
            return None;
        };
        (path.last()?.as_str() == name).then_some(path)
    });
    let path = matching_imports.next()?;
    if matching_imports.any(|other| other != path) {
        return None;
    }
    Some(path.iter().map(Name::as_str).collect::<Vec<_>>().join("."))
}

/// Classify an annotation's simple name as asserting `NotNull`/`Nullable`.
/// Shared by both the JSR-308 type-use path ([`classify_type_annotation`])
/// and the declaration-annotation path ([`apply_declaration_nullability`]).
fn classify_annotation_name(simple_name: &str) -> Option<Nullability> {
    match simple_name {
        "NonNull" | "Nonnull" | "NotNull" => Some(Nullability::NotNull),
        "Nullable" => Some(Nullability::Nullable),
        _ => None,
    }
}

/// Extract type arguments from `TYPE_ARG_LIST`.
pub fn java_type_arg_list(node: &SyntaxNode) -> Vec<TypeRef> {
    fn is_arg_type(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            SyntaxKind::CLASS_TYPE
                | SyntaxKind::PRIMITIVE_TYPE
                | SyntaxKind::ARRAY_TYPE
                | SyntaxKind::WILDCARD_TYPE
                | SyntaxKind::VAR_TYPE
        )
    }
    node.children()
        .filter_map(|c| match c.kind() {
            // Each argument is wrapped in a `TYPE_ARG` node containing the
            // actual type (or `WILDCARD_TYPE`); descend into it.
            SyntaxKind::TYPE_ARG => c
                .children()
                .find(|g| is_arg_type(g.kind()))
                .map(|g| java_type_ref(&g)),
            // Defensive: accept a bare type child too (older/edge shapes).
            k if is_arg_type(k) => Some(java_type_ref(&c)),
            _ => None,
        })
        .collect()
}

fn java_array_type(node: &SyntaxNode) -> TypeRef {
    // Element type is the first type child; Dimensions follow
    let element = node
        .children()
        .find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::CLASS_TYPE
                    | SyntaxKind::PRIMITIVE_TYPE
                    | SyntaxKind::ARRAY_TYPE
                    | SyntaxKind::VAR_TYPE
            )
        })
        .map(|n| java_type_ref(&n))
        .unwrap_or(TypeRef::Error);

    // Each `[]` pair of the DIMENSIONS node is a dimension (`int[][]` → one
    // DIMENSIONS containing two pairs). A type without one has a single
    // dimension.
    let mut dimensions = java_dimensions(
        node.children()
            .find(|c| c.kind() == SyntaxKind::DIMENSIONS)
            .into_iter()
            .flat_map(|dimensions| dimensions.children_with_tokens()),
    );
    if dimensions.is_empty() {
        dimensions.push(Box::default());
    }
    java_array_of(element, &dimensions)
}

fn java_wildcard_type(node: &SyntaxNode) -> TypeRef {
    let mut bound_dir = None;
    let mut bound_type = None;

    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Token(t) => match t.kind() {
                SyntaxKind::EXTENDS_KW => bound_dir = Some(WildcardBound::Extends),
                SyntaxKind::SUPER_KW => bound_dir = Some(WildcardBound::Super),
                _ => {}
            },
            NodeOrToken::Node(n) => match n.kind() {
                SyntaxKind::CLASS_TYPE | SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::ARRAY_TYPE => {
                    bound_type = Some(java_type_ref(&n));
                }
                _ => {}
            },
        }
    }

    let bound = match (bound_dir, bound_type) {
        (Some(dir), Some(t)) => Some((dir, Box::new(t))),
        _ => None,
    };
    TypeRef::Wildcard { bound }
}

/// Extract intersection type bounds from a Java `TYPE_BOUND` node.
/// `TYPE_BOUND` contains: primary bound + `& AdditionalBound*`
pub(crate) fn java_type_bound_types(node: &SyntaxNode) -> Vec<TypeRef> {
    node.children()
        .filter_map(|c| match c.kind() {
            SyntaxKind::CLASS_TYPE | SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::ARRAY_TYPE => {
                Some(java_type_ref(&c))
            }
            _ => None,
        })
        .collect()
}

// ── Kotlin type extraction ───────────────────────────────────────────────────

/// Extract a `TypeRef` from a Kotlin type node.
pub fn kotlin_type_ref(node: &SyntaxNode) -> TypeRef {
    let inner = kotlin_unannotated_type(node);
    // A projection owns its annotations outside the variance wrapper.
    if node
        .parent()
        .is_some_and(|p| p.kind() == SyntaxKind::KT_TYPE_PROJECTION)
    {
        return inner;
    }
    let mut preceding: Vec<_> =
        std::iter::successors(node.prev_sibling(), SyntaxNode::prev_sibling)
            .take_while(|n| n.kind() == SyntaxKind::KT_ANNOTATION)
            .collect();
    preceding.reverse();
    let annotations: Box<[_]> = preceding
        .iter()
        .flat_map(super::kotlin::annot::kt_annotation_entries)
        .collect();
    if annotations.is_empty() {
        inner
    } else {
        TypeRef::Annotated {
            annotations,
            outward: 0,
            inner: Box::new(inner),
        }
    }
}

fn kotlin_unannotated_type(node: &SyntaxNode) -> TypeRef {
    match node.kind() {
        SyntaxKind::KT_USER_TYPE => kotlin_user_type(node, false),
        SyntaxKind::KT_NULLABLE_TYPE => kotlin_nullable_type(node),
        SyntaxKind::KT_FUNCTION_TYPE => kotlin_function_type(node, false),
        SyntaxKind::KT_PAREN_TYPE => {
            // Unwrap the parenthesized type, checking for suspend modifier
            let suspend = has_suspend_in_modifier_list(node);
            if let Some(inner) = node.children().find(|c| is_kt_type_kind(c.kind())) {
                if suspend && inner.kind() == SyntaxKind::KT_FUNCTION_TYPE {
                    return kotlin_function_type(&inner, true);
                }
                return kotlin_type_ref(&inner);
            }
            TypeRef::Error
        }
        SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE => {
            if let Some(inner) = node.children().find(|c| is_kt_type_kind(c.kind())) {
                TypeRef::DefinitelyNonNull(Box::new(kotlin_type_ref(&inner)))
            } else {
                TypeRef::Error
            }
        }
        _ => TypeRef::Error,
    }
}

fn is_kt_type_kind(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_USER_TYPE
            | SyntaxKind::KT_NULLABLE_TYPE
            | SyntaxKind::KT_FUNCTION_TYPE
            | SyntaxKind::KT_PAREN_TYPE
            | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
    )
}

fn kotlin_nullable_type(node: &SyntaxNode) -> TypeRef {
    // Inner type is the first child that is a type node
    if let Some(inner) = node.children().find(|c| is_kt_type_kind(c.kind())) {
        match kotlin_type_ref(&inner) {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                ..
            } => TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                nullable: Nullability::Nullable,
            },
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                suspend,
                ..
            } => TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                suspend,
                nullable: Nullability::Nullable,
            },
            other => other,
        }
    } else {
        TypeRef::Error
    }
}

/// Extract `KT_USER_TYPE`: `com.example.List<T>`.
fn kotlin_user_type(node: &SyntaxNode, _nullable: bool) -> TypeRef {
    // KT_USER_TYPE contains: qualifier segments (also KT_USER_TYPE) + KT_NAME_REF
    // + KT_TYPE_ARG_LIST. A simple unqualified name (e.g. `String`, or a bare
    // type parameter `T`) has no KT_NAME_REF wrapper — the IDENT is a direct
    // token child of KT_USER_TYPE, so this also walks tokens, not just nodes.
    let mut segments: Vec<Name> = Vec::new();
    let mut type_args: Vec<TypeRef> = Vec::new();
    let mut prefix = Vec::<Box<[TypeRef]>>::new();

    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) => match n.kind() {
                SyntaxKind::KT_USER_TYPE => {
                    // Qualified prefix — recursively collect
                    if let TypeRef::Named {
                        qualifier,
                        name,
                        qualifier_args,
                        type_args: args,
                        ..
                    } = kotlin_user_type(&n, false)
                    {
                        prefix.extend(qualifier_args);
                        segments.extend(qualifier);
                        prefix.resize_with(segments.len(), Box::default);
                        prefix.push(args);
                        segments.push(name);
                    }
                }
                SyntaxKind::KT_NAME_REF => {
                    if let Some(text) = ident_text(&n) {
                        segments.push(Name::new(text));
                    }
                }
                SyntaxKind::KT_TYPE_ARG_LIST => {
                    type_args.extend(kotlin_type_arg_list(&n));
                }
                _ => {}
            },
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                segments.push(Name::new(vlie_parser::identifier_name(t.text())));
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::DOT && !segments.is_empty() => {
                if prefix.len() < segments.len() {
                    prefix.push(std::mem::take(&mut type_args).into_boxed_slice());
                }
            }
            NodeOrToken::Token(_) => {}
        }
    }

    let name = segments.pop().unwrap_or_else(|| Name::new(""));
    if prefix.iter().all(|args| args.is_empty()) {
        prefix.clear();
    }
    TypeRef::Named {
        qualifier: segments.into_boxed_slice(),
        name,
        type_args: type_args.into_boxed_slice(),
        qualifier_args: prefix.into_boxed_slice(),
        nullable: Nullability::NotNull,
    }
}

/// The type arguments a `KT_TYPE_ARG_LIST` writes, each as a declaration's
/// type is read. A star projection is an unbounded wildcard.
pub fn kotlin_type_arg_list(node: &SyntaxNode) -> Vec<TypeRef> {
    let Some(list) = kotlin::KtTypeArgList::cast(node.clone()) else {
        return Vec::new();
    };
    list.type_projections()
        .map(|proj| {
            let c = proj.syntax();
            // KT_TYPE_PROJECTION contains optional KT_MODIFIER_LIST (for `in`/`out`) + type
            // STAR projection → Wildcard with no bound
            let is_star = c.children_with_tokens().any(|t| match t {
                NodeOrToken::Token(tok) => tok.kind() == SyntaxKind::STAR,
                _ => false,
            });
            if is_star {
                return TypeRef::Wildcard { bound: None };
            }
            // Extract variance from KT_MODIFIER_LIST
            let variance = c
                .children()
                .find(|n| n.kind() == SyntaxKind::KT_MODIFIER_LIST)
                .map(|ml| kotlin_projection_variance(&ml))
                .unwrap_or(Variance::Invariant);
            // Type node
            let type_node = c.children().find(|n| is_kt_type_kind(n.kind()));
            let inner = type_node
                .map(|n| kotlin_type_ref(&n))
                .unwrap_or(TypeRef::Error);
            let projected = match variance {
                Variance::Covariant => TypeRef::Wildcard {
                    bound: Some((WildcardBound::Extends, Box::new(inner))),
                },
                Variance::Contravariant => TypeRef::Wildcard {
                    bound: Some((WildcardBound::Super, Box::new(inner))),
                },
                Variance::Invariant => inner,
            };
            let annotations: Box<[_]> = c
                .children()
                .filter(|node| node.kind() == SyntaxKind::KT_ANNOTATION)
                .flat_map(|node| super::kotlin::annot::kt_annotation_entries(&node))
                .chain(super::kotlin::annot::kt_annotations(c))
                .collect();
            if annotations.is_empty() {
                projected
            } else {
                TypeRef::Annotated {
                    annotations,
                    outward: 0,
                    inner: Box::new(projected),
                }
            }
        })
        .collect()
}

fn kotlin_projection_variance(modifier_list: &SyntaxNode) -> Variance {
    for child in modifier_list.children_with_tokens() {
        if let NodeOrToken::Token(t) = child {
            // `out` is a soft keyword lexed as `IDENT`; `in` is the hard keyword
            // `KT_IN_KW` (and, in some positions, also accepted as an `IDENT`).
            match t.kind() {
                SyntaxKind::KT_IN_KW => return Variance::Contravariant,
                SyntaxKind::IDENT => match t.text() {
                    "out" => return Variance::Covariant,
                    "in" => return Variance::Contravariant,
                    _ => {}
                },
                _ => {}
            }
        }
    }
    Variance::Invariant
}

/// Extract a `KT_FUNCTION_TYPE` node.
///
/// The receiver of `Foo.(A) -> R` is **not** wrapped in a `KT_RECEIVER_TYPE`
/// node here (unlike a function/property declaration's receiver) — the parser
/// emits it as a bare type node directly preceding the `DOT` and `KT_PARAM_LIST`
/// children. A `KT_RECEIVER_TYPE` wrapper is still accepted defensively. Either
/// way, the grammar guarantees at most one type child appears before the
/// parameter list (the optional receiver) and exactly one after it (the return
/// type), so `seen_param_list` alone disambiguates the two without needing to
/// look at the `DOT` token.
fn kotlin_function_type(node: &SyntaxNode, force_suspend: bool) -> TypeRef {
    let mut receiver: Option<Box<TypeRef>> = None;
    let mut params: Vec<TypeRef> = Vec::new();
    let mut ret = Box::new(TypeRef::Error);
    let mut suspend = force_suspend || has_ident_token(node, "suspend");
    let context = node
        .children()
        .filter(|n| n.kind() == SyntaxKind::KT_CONTEXT_RECEIVER_LIST)
        .flat_map(|list| list.children())
        .filter_map(|p| {
            if is_kt_type_kind(p.kind()) {
                return Some(kotlin_type_ref(&p));
            }
            p.children()
                .find(|n| is_kt_type_kind(n.kind()))
                .map(|t| kotlin_type_ref(&t))
                .or_else(|| {
                    ident_text(&p).map(|name| TypeRef::Named {
                        qualifier: Box::default(),
                        name: Name::new(name),
                        type_args: Box::default(),
                        qualifier_args: Box::default(),
                        nullable: Nullability::NotNull,
                    })
                })
        })
        .collect();
    let mut seen_param_list = false;

    for child in node.children() {
        match child.kind() {
            SyntaxKind::KT_MODIFIER_LIST if has_ident_token(&child, "suspend") => {
                suspend = true;
            }
            SyntaxKind::KT_RECEIVER_TYPE => {
                if let Some(t) = child.children().find(|n| is_kt_type_kind(n.kind())) {
                    receiver = Some(Box::new(kotlin_type_ref(&t)));
                }
            }
            SyntaxKind::KT_PARAM_LIST => {
                seen_param_list = true;
                // Parameters: `(A, B, C)`
                for param in child
                    .children()
                    .filter(|n| n.kind() == SyntaxKind::KT_PARAM)
                {
                    if let Some(t) = param.children().find(|n| is_kt_type_kind(n.kind())) {
                        params.push(kotlin_type_ref(&t));
                    }
                }
            }
            k if is_kt_type_kind(k) => {
                if seen_param_list {
                    ret = Box::new(kotlin_type_ref(&child));
                } else {
                    receiver = Some(Box::new(kotlin_type_ref(&child)));
                }
            }
            _ => {}
        }
    }

    TypeRef::Function {
        context,
        receiver,
        params: params.into_boxed_slice(),
        ret,
        suspend,
        nullable: Nullability::NotNull,
    }
}

fn has_suspend_in_modifier_list(node: &SyntaxNode) -> bool {
    if let Some(ml) = node
        .children()
        .find(|n| n.kind() == SyntaxKind::KT_MODIFIER_LIST)
    {
        has_ident_token(&ml, "suspend")
    } else {
        false
    }
}

// ── Kotlin type parameter extraction ─────────────────────────────────────────

/// Extract type params from a `KT_TYPE_PARAM_LIST` node.
pub fn kotlin_type_params(node: &SyntaxNode) -> Box<[super::TypeParam]> {
    kotlin::KtTypeParamList::cast(node.clone())
        .map(|list| {
            list.type_params()
                .map(|tp| kotlin_type_param(tp.syntax()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
        .into_boxed_slice()
}

/// Merge Kotlin `where`-clause constraints into an already-extracted type-param
/// list. A `where T : Bound` names a type parameter and appends `Bound` to its
/// upper bounds — semantically identical to the inline `<T : Bound>` form. A
/// constraint naming no listed parameter is ignored. Returns the params with the
/// where-clause bounds folded in.
pub fn kotlin_merge_where_constraints(
    mut params: Vec<super::TypeParam>,
    constraint_list: &SyntaxNode,
) -> Vec<super::TypeParam> {
    use vlie_parser::ast::kotlin::{HasType, KtTypeConstraintList};
    let Some(list) = KtTypeConstraintList::cast(constraint_list.clone()) else {
        return params;
    };
    for c in list.type_constraints() {
        // The constrained name is parsed as a `KT_NAME_REF` (it references a
        // type parameter declared earlier), so read it from that child rather
        // than via `HasName`.
        let Some(name) = c
            .syntax()
            .children()
            .find(|n| n.kind() == SyntaxKind::KT_NAME_REF)
            .and_then(|n| ident_text(&n))
        else {
            continue;
        };
        let Some(ty) = c.type_() else {
            continue;
        };
        let bound = kotlin_type_ref(ty.syntax());
        if let Some(tp) = params.iter_mut().find(|p| p.name.as_str() == name) {
            let mut bounds = tp.bounds.to_vec();
            bounds.push(bound);
            tp.bounds = bounds.into_boxed_slice();
        }
    }
    params
}

fn kotlin_type_param(node: &SyntaxNode) -> super::TypeParam {
    let mut name = Name::new("");
    let mut bounds: Vec<TypeRef> = Vec::new();
    let mut is_reified = false;

    // KT_TYPE_PARAM: KT_MODIFIER_LIST? KT_NAME COLON type?
    let ml = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST);
    let variance = ml
        .as_ref()
        .map(kotlin_projection_variance)
        .unwrap_or(Variance::Invariant);
    if let Some(ml) = &ml
        && has_ident_token(ml, "reified")
    {
        is_reified = true;
    }

    for child in node.children() {
        match child.kind() {
            SyntaxKind::KT_NAME => {
                if let Some(t) = ident_text(&child) {
                    name = Name::new(t);
                }
            }
            k if is_kt_type_kind(k) => {
                bounds.push(kotlin_type_ref(&child));
            }
            _ => {}
        }
    }

    super::TypeParam {
        name,
        bounds: bounds.into_boxed_slice(),
        variance,
        is_reified,
        annotations: Box::new([]),
    }
}

// ── Java type parameter extraction ───────────────────────────────────────────

/// Extract type params from a `TYPE_PARAM_LIST` node.
pub fn java_type_params(node: &SyntaxNode) -> Box<[super::TypeParam]> {
    java::TypeParamList::cast(node.clone())
        .map(|list| {
            list.type_params()
                .map(|tp| java_type_param(tp.syntax()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
        .into_boxed_slice()
}

fn java_type_param(node: &SyntaxNode) -> super::TypeParam {
    let mut name = Name::new("");
    let mut bounds: Vec<TypeRef> = Vec::new();
    let mut annotations = Vec::new();

    for child in node.children_with_tokens() {
        match child {
            // The type-param name is wrapped in a NAME node (or, in recovery, a bare
            // IDENT). A non-first type param in a list (`<A, B>`'s `B`) carries the
            // separating whitespace as the NAME node's own leading trivia, so the
            // IDENT must be found within the node rather than assumed to be its
            // first token.
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME && name.as_str().is_empty() => {
                if let Some(t) = ident_text(&n) {
                    name = Name::new(t);
                }
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT && name.as_str().is_empty() => {
                name = Name::new(vlie_parser::identifier_name(t.text()));
            }
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::TYPE_BOUND => {
                bounds.extend(super::types::java_type_bound_types(&n));
            }
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::ANNOTATION => {
                annotations.extend(super::java::attr::java_annotation(&n));
            }
            _ => {}
        }
    }

    // Intersection bound: `T extends A & B` → multiple bounds; store as Intersection if >1
    let bounds_box = if bounds.len() > 1 {
        Box::new([TypeRef::Intersection(bounds.into_boxed_slice())]) as Box<[TypeRef]>
    } else {
        bounds.into_boxed_slice()
    };

    super::TypeParam {
        name,
        bounds: bounds_box,
        variance: Variance::Invariant,
        is_reified: false,
        annotations: annotations.into_boxed_slice(),
    }
}

// ── Shared utilities ─────────────────────────────────────────────────────────

/// Get the text of the first IDENT token inside a NAME_REF or KT_NAME_REF node.
pub(crate) fn ident_text(node: &SyntaxNode) -> Option<String> {
    use rowan::NodeOrToken;
    node.children_with_tokens().find_map(|c| match c {
        NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
            Some(vlie_parser::identifier_name(t.text()).to_owned())
        }
        _ => None,
    })
}

/// Check whether a node has an IDENT token child with the given text.
pub(crate) fn has_ident_token(node: &SyntaxNode, text: &str) -> bool {
    use rowan::NodeOrToken;
    node.children_with_tokens().any(|c| match c {
        NodeOrToken::Token(t) => t.kind() == SyntaxKind::IDENT && t.text() == text,
        _ => false,
    })
}
