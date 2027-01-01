// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J43001 to J43006 — the declared-type advice for `Optional` and
//! collections (SPC-1843): `Optional` as a field or parameter type, a
//! collection-returning method that returns `null`, an `Optional` of a
//! collection, of an `Optional`, or as a collection's element, and a
//! `static final` collection nothing mutates.
//!
//! Every code reads declared types only, so no flow is needed, and every
//! code is off by default. One walk of the file serves the codes that are
//! on, and a file with all six off is not walked.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{TypeId, WellKnownType};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::{declared_class, ident_text};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The declared-type advice for `Optional` and collections.
pub struct DeclaredTypeAdviceCheck;

const CODES: &[DiagnosticKind] = &[
    DiagnosticKind::OptionalAsFieldOrParameterType,
    DiagnosticKind::ReturnsNullInsteadOfEmpty,
    DiagnosticKind::OptionalOfCollection,
    DiagnosticKind::NestedOptionalType,
    DiagnosticKind::OptionalAsCollectionElement,
    DiagnosticKind::MutableStaticFinalCollection,
];

/// Annotations that say a method may return `null` on purpose.
const NULLABLE_ANNOTATIONS: &[&str] = &["Nullable", "CheckForNull", "NullableDecl"];

/// Methods that read a collection or map without changing it, or handing out
/// a view that can. A use of the field any other way counts as a mutation.
const READ_ONLY_METHODS: &[&str] = &[
    "contains",
    "containsAll",
    "containsKey",
    "containsValue",
    "equals",
    "forEach",
    "get",
    "getOrDefault",
    "hashCode",
    "indexOf",
    "isEmpty",
    "lastIndexOf",
    "size",
    "stream",
    "toString",
];

impl SemanticCheck for DeclaredTypeAdviceCheck {
    fn name(&self) -> &'static str {
        "DeclaredTypeAdviceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        CODES
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(DeclaredTypeAdviceVisitor)
    }
}

struct DeclaredTypeAdviceVisitor;

impl SemanticVisitor for DeclaredTypeAdviceVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::SOURCE_FILE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let enabled: Vec<DiagnosticKind> = CODES
            .iter()
            .copied()
            .filter(|kind| cx.check_enabled(*kind))
            .collect();
        if enabled.is_empty() {
            return;
        }
        for kind in &enabled {
            vlie_runtime::counters::record_check(*kind);
        }
        let advice = Advice {
            cx,
            enabled: &enabled,
            mutated: std::cell::OnceCell::new(),
        };
        for n in node.descendants() {
            match n.kind() {
                SyntaxKind::FIELD_DECL => advice.field(node, &n, out),
                SyntaxKind::PARAM => advice.parameter(&n, out),
                SyntaxKind::METHOD_DECL => advice.method(&n, out),
                SyntaxKind::CLASS_TYPE => advice.type_arguments(&n, out),
                SyntaxKind::TYPE_ARG_LIST
                    if n.parent()
                        .is_some_and(|p| p.kind() == SyntaxKind::CALL_EXPR) =>
                {
                    advice.call_type_arguments(&n, out);
                }
                _ => {}
            }
        }
    }
}

/// What a declared type is, as far as the advice cares.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Shape {
    Optional,
    Array,
    /// A collection or map, with the noun and the simple name the advice uses.
    Container {
        noun: &'static str,
        name: SmolStr,
    },
    Other,
}

impl Shape {
    /// The noun that names an array, collection or map, none for any other
    /// shape.
    fn container_noun(&self) -> Option<&'static str> {
        match self {
            Shape::Array => Some("array"),
            Shape::Container { noun, .. } => Some(noun),
            Shape::Optional | Shape::Other => None,
        }
    }
}

/// Whether a method overrides one, and where the overridden one is declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Overrides {
    No,
    Source,
    Library,
}

/// Whether `kind` is a class, interface, enum, record or annotation
/// interface declaration.
fn is_named_type_decl(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
    )
}

/// The `null` literals the expression `expr` can yield: itself, through a
/// parenthesis or a cast, either branch of a conditional, and each result of
/// a switch expression, its arrow bodies and its `yield` statements.
fn null_results(expr: &SyntaxNode, out: &mut Vec<SyntaxNode>) {
    match expr.kind() {
        SyntaxKind::LITERAL_EXPR if is_null_literal(expr) => out.push(expr.clone()),
        SyntaxKind::PAREN_EXPR => expr.children().for_each(|c| null_results(&c, out)),
        SyntaxKind::CAST_EXPR => {
            if let Some(operand) = expr.children().last() {
                null_results(&operand, out);
            }
        }
        SyntaxKind::TERNARY_EXPR => expr.children().skip(1).for_each(|c| null_results(&c, out)),
        SyntaxKind::SWITCH_EXPR => {
            let mut work: Vec<SyntaxNode> = expr
                .children()
                .filter(|c| c.kind() == SyntaxKind::SWITCH_BODY)
                .collect();
            while let Some(node) = work.pop() {
                for child in node.children() {
                    match child.kind() {
                        SyntaxKind::SWITCH_RULE => {
                            let after_arrow = child
                                .children_with_tokens()
                                .skip_while(|e| e.kind() != SyntaxKind::ARROW)
                                .filter_map(|e| e.into_node());
                            for body in after_arrow {
                                if body.kind() == SyntaxKind::BLOCK {
                                    work.push(body);
                                } else {
                                    null_results(&body, out);
                                }
                            }
                        }
                        SyntaxKind::YIELD_STMT => {
                            child.children().for_each(|c| null_results(&c, out));
                        }
                        SyntaxKind::SWITCH_EXPR | SyntaxKind::LAMBDA_EXPR => {}
                        _ => work.push(child),
                    }
                }
            }
        }
        _ => {}
    }
}

struct Advice<'a, 'db> {
    cx: &'a SemanticContext<'db>,
    enabled: &'a [DiagnosticKind],
    mutated: std::cell::OnceCell<FxHashSet<String>>,
}

impl Advice<'_, '_> {
    fn on(&self, kind: DiagnosticKind) -> bool {
        self.enabled.contains(&kind)
    }

    /// The shape of the type written at `ty`.
    fn shape(&self, ty: &SyntaxNode) -> Shape {
        match ty.kind() {
            SyntaxKind::ARRAY_TYPE => Shape::Array,
            SyntaxKind::CLASS_TYPE => {
                let type_ref = vlie_item_tree::java_type_ref(ty);
                match self.cx.resolve_type_ref_at(ty, &type_ref) {
                    Some(tid) => self.shape_of(tid),
                    None => Shape::Other,
                }
            }
            _ => Shape::Other,
        }
    }

    fn shape_of(&self, tid: TypeId<'_>) -> Shape {
        let db = self.cx.db();
        if tid.is(db, WellKnownType::JavaUtilOptional) {
            return Shape::Optional;
        }
        let Some(noun) = self.container_noun(tid) else {
            return Shape::Other;
        };
        let fqn = tid.fqn(db);
        let name = fqn
            .class_path
            .last()
            .map_or_else(SmolStr::default, |n| SmolStr::from(n.as_str()));
        Shape::Container { noun, name }
    }

    /// `collection` or `map` when `tid` is `java.util.Collection` or
    /// `java.util.Map` or inherits from one.
    fn container_noun(&self, tid: TypeId<'_>) -> Option<&'static str> {
        let db = self.cx.db();
        let mut seen = FxHashSet::default();
        let mut work = vec![tid];
        while let Some(next) = work.pop() {
            if !seen.insert(next) {
                continue;
            }
            if next.is(db, WellKnownType::JavaUtilCollection) {
                return Some("collection");
            }
            if next.is(db, WellKnownType::JavaUtilMap) {
                return Some("map");
            }
            work.extend(vlie_inference_bodies::direct_supertypes(
                db,
                self.cx.view(),
                next,
            ));
        }
        None
    }

    /// The type a field, parameter or method declares, as written.
    fn declared_type(decl: &SyntaxNode) -> Option<SyntaxNode> {
        decl.children().find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE | SyntaxKind::PRIMITIVE_TYPE
            )
        })
    }

    /// Whether `decl` carries an annotation whose simple name is in `names`.
    fn annotated(decl: &SyntaxNode, names: &[&str]) -> bool {
        decl.children()
            .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .is_some_and(|modifiers| {
                modifiers
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
                    .filter_map(|a| annotation_name(&a))
                    .any(|name| names.contains(&name.as_str()))
            })
    }

    fn has_modifier(decl: &SyntaxNode, kind: SyntaxKind) -> bool {
        decl.children()
            .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .is_some_and(|modifiers| {
                modifiers
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .any(|t| t.kind() == kind)
            })
    }

    /// Whether `node` writes array dimensions of its own, after a variable
    /// name or a method's parameter list, or marks a variable-arity
    /// parameter, which make its declared type an array of what the type
    /// names.
    fn has_array_suffix(node: &SyntaxNode) -> bool {
        node.children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::DIMENSIONS || e.kind() == SyntaxKind::ELLIPSIS)
    }

    /// Whether `field` is a field of an interface or an annotation interface,
    /// which is implicitly `static` and `final` (JLS 9.3).
    fn in_interface(field: &SyntaxNode) -> bool {
        field
            .parent()
            .and_then(|body| body.parent())
            .is_some_and(|owner| {
                matches!(
                    owner.kind(),
                    SyntaxKind::INTERFACE_DECL | SyntaxKind::ANNOTATION_DECL
                )
            })
    }

    /// J43001 on a field and J43006 on a `static final` collection.
    fn field(&self, root: &SyntaxNode, decl: &SyntaxNode, out: &mut Vec<Diagnostic>) {
        let Some(ty) = Self::declared_type(decl) else {
            return;
        };
        let shape = self.shape(&ty);
        let plain = decl
            .children()
            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
            .any(|d| !Self::has_array_suffix(&d));
        if shape == Shape::Optional
            && plain
            && self.on(DiagnosticKind::OptionalAsFieldOrParameterType)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::OptionalAsFieldOrParameterType,
                ty.text_range(),
            ));
        }
        let constant = Self::in_interface(decl)
            || (Self::has_modifier(decl, SyntaxKind::STATIC_KW)
                && Self::has_modifier(decl, SyntaxKind::FINAL_KW));
        if matches!(shape, Shape::Container { .. })
            && constant
            && self.on(DiagnosticKind::MutableStaticFinalCollection)
        {
            self.mutable_static_final(root, decl, out);
        }
    }

    /// J43006 on each declarator of `decl` that a mutable collection
    /// initializes and nothing in the file mutates.
    fn mutable_static_final(
        &self,
        root: &SyntaxNode,
        decl: &SyntaxNode,
        out: &mut Vec<Diagnostic>,
    ) {
        for declarator in decl
            .children()
            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
        {
            let Some(name) = declarator
                .children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .and_then(|n| ident_text(&n))
            else {
                continue;
            };
            if Self::has_array_suffix(&declarator) {
                continue;
            }
            let Some(init) = declarator
                .children()
                .find(|c| c.kind() == SyntaxKind::NEW_EXPR)
            else {
                continue;
            };
            if init.children().any(|c| c.kind() == SyntaxKind::CLASS_BODY) {
                continue;
            }
            let created = init
                .children()
                .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                .map(|c| self.shape(&c));
            if !matches!(created, Some(Shape::Container { .. }))
                || self
                    .mutated
                    .get_or_init(|| mutated_names(root))
                    .contains(&name)
            {
                continue;
            }
            out.push(Diagnostic::with_args(
                DiagnosticKind::MutableStaticFinalCollection,
                init.text_range(),
                [SmolStr::from(name)],
            ));
        }
    }

    /// J43001 on a method or constructor parameter. An override takes the
    /// parameter type of the method it overrides, so it stays silent.
    fn parameter(&self, param: &SyntaxNode, out: &mut Vec<Diagnostic>) {
        if !self.on(DiagnosticKind::OptionalAsFieldOrParameterType) || Self::has_array_suffix(param)
        {
            return;
        }
        let Some(owner) = param
            .parent()
            .filter(|list| list.kind() == SyntaxKind::PARAM_LIST)
            .and_then(|list| list.parent())
            .filter(|owner| {
                matches!(
                    owner.kind(),
                    SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
                )
            })
        else {
            return;
        };
        if Self::annotated(&owner, &["Override"])
            || (owner.kind() == SyntaxKind::METHOD_DECL && self.overrides(&owner) != Overrides::No)
        {
            return;
        }
        let Some(ty) = Self::declared_type(param) else {
            return;
        };
        if self.shape(&ty) == Shape::Optional {
            out.push(Diagnostic::new(
                DiagnosticKind::OptionalAsFieldOrParameterType,
                ty.text_range(),
            ));
        }
    }

    /// What `method` overrides: a method declared in this workspace's
    /// sources (including a local class), one only a library declares,
    /// or none. A method with no identifiable owner, as in an anonymous
    /// class, counts as overriding a library method.
    fn overrides(&self, method: &SyntaxNode) -> Overrides {
        let cx = self.cx;
        let db = cx.db();
        let static_or_private = method
            .children()
            .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .into_iter()
            .flat_map(|m| m.children_with_tokens())
            .any(|t| matches!(t.kind(), SyntaxKind::STATIC_KW | SyntaxKind::PRIVATE_KW));
        if static_or_private {
            return Overrides::No;
        }
        let Some(name) = method
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| ident_text(&n))
        else {
            return Overrides::Library;
        };
        let arity = method
            .children()
            .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
            .map_or(0, |l| {
                l.children()
                    .filter(|c| c.kind() == SyntaxKind::PARAM)
                    .count()
            });
        let Some(owner) = method
            .parent()
            .filter(|body| body.kind() == SyntaxKind::CLASS_BODY)
            .and_then(|body| body.parent())
            .filter(|decl| is_named_type_decl(decl.kind()))
        else {
            return Overrides::Library;
        };
        let Some(own) = declared_class(cx, &owner) else {
            return Overrides::Library;
        };
        let name = vlie_item_tree::Name::new(name.as_str());
        let matches_method = |params, visibility, modifiers: vlie_item_tree::Modifiers| {
            params == arity
                && visibility != vlie_item_tree::Visibility::Private
                && !modifiers.contains(vlie_item_tree::Modifiers::STATIC)
        };
        let mut seen = FxHashSet::default();
        let mut work = vlie_inference_bodies::direct_supertypes(db, cx.view(), own);
        let mut found = Overrides::No;
        while let Some(tid) = work.pop() {
            if !seen.insert(tid) {
                continue;
            }
            if let Some(members) = vlie_hir_queries::local_or_anon_members(db, tid) {
                if members.iter().any(|member| {
                    matches!(member, vlie_item_tree::MemberItem::Method(m) if m.name == name
                        && matches_method(m.params.len(), m.visibility, m.modifiers))
                }) {
                    return Overrides::Source;
                }
            } else {
                let decl = cx.type_decl(tid);
                if decl.members_by_name(db, &name).iter().any(|m| {
                    matches!(&m.kind, vlie_declaration_types::MemberDeclKind::Method { params, .. }
                        if matches_method(decl.member_param_count(db, m.member_index)
                            .unwrap_or(params.len()), m.visibility, m.modifiers))
                }) {
                    if matches!(decl.origin(), vlie_salsa::DeclOrigin::Source(_)) {
                        return Overrides::Source;
                    }
                    found = Overrides::Library;
                }
            }
            work.extend(vlie_inference_bodies::direct_supertypes(db, cx.view(), tid));
        }
        found
    }

    /// J43002 on each `return null;` of a method that returns an array,
    /// collection or map, including a null a conditional, a cast, a
    /// parenthesis or a switch expression yields. A method annotated as
    /// nullable returns `null` on purpose, and an override of a library
    /// method answers to that method's contract, so both stay silent.
    fn method(&self, method: &SyntaxNode, out: &mut Vec<Diagnostic>) {
        if !self.on(DiagnosticKind::ReturnsNullInsteadOfEmpty)
            || Self::annotated(method, NULLABLE_ANNOTATIONS)
        {
            return;
        }
        let Some(ty) = Self::declared_type(method) else {
            return;
        };
        if Self::type_use_nullable(&ty) {
            return;
        }
        let shape = if Self::has_array_suffix(method) {
            Shape::Array
        } else {
            self.shape(&ty)
        };
        let Some(noun) = shape.container_noun() else {
            return;
        };
        let overridden = self.overrides(method);
        let declared_override = Self::annotated(method, &["Override"]);
        if overridden == Overrides::Library || (declared_override && overridden == Overrides::No) {
            return;
        }
        let Some(body) = method.children().find(|c| c.kind() == SyntaxKind::BLOCK) else {
            return;
        };
        // A lambda or a class declared in the body returns for itself.
        let mut work = vec![body];
        while let Some(node) = work.pop() {
            for child in node.children() {
                match child.kind() {
                    SyntaxKind::LAMBDA_EXPR
                    | SyntaxKind::CLASS_BODY
                    | SyntaxKind::CLASS_DECL
                    | SyntaxKind::INTERFACE_DECL
                    | SyntaxKind::ENUM_DECL
                    | SyntaxKind::RECORD_DECL => {}
                    SyntaxKind::RETURN_STMT => {
                        let mut nulls = Vec::new();
                        for result in child.children() {
                            null_results(&result, &mut nulls);
                        }
                        out.extend(nulls.into_iter().map(|null| {
                            Diagnostic::with_args(
                                DiagnosticKind::ReturnsNullInsteadOfEmpty,
                                null.text_range(),
                                [SmolStr::new_static(noun)],
                            )
                        }));
                    }
                    _ => work.push(child),
                }
            }
        }
    }

    /// Whether the return type `ty` carries a nullable type-use annotation of
    /// its own, such as `java.util.@Nullable List<String>` or
    /// `String @Nullable []`, and not one on a type argument.
    fn type_use_nullable(ty: &SyntaxNode) -> bool {
        ty.descendants()
            .filter(|a| a.kind() == SyntaxKind::ANNOTATION)
            .filter(|a| {
                !a.ancestors()
                    .take_while(|n| n != ty)
                    .any(|n| n.kind() == SyntaxKind::TYPE_ARG_LIST)
            })
            .filter_map(|a| annotation_name(&a))
            .any(|name| NULLABLE_ANNOTATIONS.contains(&name.as_str()))
    }

    /// J43003 on an explicit type argument of a call to an `Optional`
    /// method, as in `Optional.<List<String>>empty()`.
    fn call_type_arguments(&self, list: &SyntaxNode, out: &mut Vec<Diagnostic>) {
        if !self.on(DiagnosticKind::OptionalOfCollection) {
            return;
        }
        let Some(receiver) = list
            .parent()
            .and_then(|access| access.first_child())
            .filter(|r| {
                matches!(
                    r.kind(),
                    SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR
                )
            })
        else {
            return;
        };
        let written = vlie_parse_queries::positioning::source_text(&receiver);
        let mut names: Vec<&str> = written.split('.').collect();
        let Some(last) = names.pop() else {
            return;
        };
        let type_ref = vlie_item_tree::TypeRef::named(
            names
                .into_iter()
                .map(vlie_item_tree::Name::new)
                .collect::<Vec<_>>(),
            vlie_item_tree::Name::new(last),
        );
        if self
            .cx
            .resolve_type_ref_at(&receiver, &type_ref)
            .is_none_or(|tid| !tid.is(self.cx.db(), WellKnownType::JavaUtilOptional))
        {
            return;
        }
        for arg in Self::type_argument_types(list) {
            if let Some(noun) = self.shape(&arg).container_noun() {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::OptionalOfCollection,
                    arg.text_range(),
                    [SmolStr::new_static(noun)],
                ));
            }
        }
    }

    /// The class and array types a type-argument list names.
    fn type_argument_types(list: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
        list.children()
            .filter(|c| c.kind() == SyntaxKind::TYPE_ARG)
            .filter_map(|a| {
                a.children()
                    .find(|c| matches!(c.kind(), SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE))
            })
    }

    /// J43003, J43004 and J43005 on the type arguments of the class type
    /// `ty`.
    fn type_arguments(&self, ty: &SyntaxNode, out: &mut Vec<Diagnostic>) {
        const ARGUMENT_CODES: [DiagnosticKind; 3] = [
            DiagnosticKind::OptionalOfCollection,
            DiagnosticKind::NestedOptionalType,
            DiagnosticKind::OptionalAsCollectionElement,
        ];
        if !ARGUMENT_CODES.iter().any(|kind| self.on(*kind)) {
            return;
        }
        let Some(list) = ty
            .children()
            .find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
        else {
            return;
        };
        let outer = self.shape(ty);
        if !matches!(outer, Shape::Optional | Shape::Container { .. }) {
            return;
        }
        for arg in Self::type_argument_types(&list) {
            let inner = self.shape(&arg);
            let (kind, args) = match (&outer, &inner) {
                (Shape::Optional, inner) if inner.container_noun().is_some() => (
                    DiagnosticKind::OptionalOfCollection,
                    vec![SmolStr::new_static(
                        inner.container_noun().unwrap_or_default(),
                    )],
                ),
                (Shape::Optional, Shape::Optional) => {
                    (DiagnosticKind::NestedOptionalType, Vec::new())
                }
                (Shape::Container { name, .. }, Shape::Optional) => (
                    DiagnosticKind::OptionalAsCollectionElement,
                    vec![name.clone()],
                ),
                _ => continue,
            };
            if self.on(kind) {
                out.push(Diagnostic::with_args(kind, arg.text_range(), args));
            }
        }
    }
}

/// The simple name of `annotation`.
fn annotation_name(annotation: &SyntaxNode) -> Option<SmolStr> {
    annotation
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::NAME_REF)
        .filter_map(|n| ident_text(&n))
        .last()
        .map(SmolStr::from)
}

fn is_null_literal(literal: &SyntaxNode) -> bool {
    literal
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .any(|t| t.kind() == SyntaxKind::NULL_LITERAL)
}

/// Names the file uses for anything but reading a
/// collection with a method of [`READ_ONLY_METHODS`]. A use of a local or a
/// parameter of the same name counts as one, which keeps the advice silent
/// where it can't tell.
fn mutated_names(root: &SyntaxNode) -> FxHashSet<String> {
    root.descendants()
        .filter(|n| n.kind() == SyntaxKind::NAME_REF)
        .filter(|reference| !is_read_only_receiver(reference))
        .filter_map(|reference| ident_text(&reference))
        .collect()
}

/// Whether the name `reference` is the receiver of a call to a method of
/// [`READ_ONLY_METHODS`].
fn is_read_only_receiver(reference: &SyntaxNode) -> bool {
    let Some(parent) = reference.parent() else {
        return false;
    };
    // `NAME` alone, or `this.NAME` and `Type.NAME`, where the name is the
    // last segment of a field access.
    let operand = match parent.kind() {
        SyntaxKind::NAME_EXPR => parent,
        SyntaxKind::FIELD_ACCESS_EXPR
            if parent
                .children()
                .filter(|c| c.kind() == SyntaxKind::NAME_REF)
                .last()
                .as_ref()
                == Some(reference) =>
        {
            parent
        }
        _ => return false,
    };
    // `for (T x : NAME)` only reads the collection.
    if operand
        .parent()
        .is_some_and(|p| p.kind() == SyntaxKind::FOR_EACH_STMT)
        && operand.kind() == SyntaxKind::NAME_EXPR
        && operand.prev_sibling().is_some()
    {
        return true;
    }
    let Some(access) = operand
        .parent()
        .filter(|p| p.kind() == SyntaxKind::FIELD_ACCESS_EXPR)
        .filter(|p| p.first_child().as_ref() == Some(&operand))
    else {
        return false;
    };
    let is_called = access.parent().is_some_and(|p| {
        p.kind() == SyntaxKind::CALL_EXPR && p.first_child().as_ref() == Some(&access)
    });
    is_called
        && access
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .last()
            .and_then(|m| ident_text(&m))
            .is_some_and(|m| READ_ONLY_METHODS.contains(&m.as_str()))
}
