// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J32006 `ValueBasedWhereIdentityExpected` where the source writes the type
//! out: javac's `Check.checkRequiresIdentity` reads each type it attributes
//! at a class's supertypes and type parameters, a method's type parameters
//! and return type, a variable's declared type, a cast, a binding pattern, a
//! class instance creation and an explicit type argument, and warns when the
//! type gives a value-based class to a type parameter marked
//! `@jdk.internal.RequiresIdentity` (`Check.RequiresIdentityVisitor`).
//!
//! The written type is read as javac reads its attributed type: a class
//! type's arguments and its enclosing type's, a wildcard's bound, an
//! array's element type and the one bound of a type variable. A type the
//! source leaves to inference, `var`, a lambda parameter with no type or a
//! diamond, is the body inference post-pass's concern, as are a call's
//! arguments.
//!
//! javac checks a variable's type and a method's return type and type
//! parameters in the environment around the declaration, so the
//! declaration's own `@SuppressWarnings` doesn't silence the warning there.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor, TypeNameAt, type_name_at,
};

const KIND: DiagnosticKind = DiagnosticKind::ValueBasedWhereIdentityExpected;

/// J32006 at a written type passing a value-based class to an
/// identity-requiring type parameter.
pub struct RequiresIdentityTypeCheck;

impl SemanticCheck for RequiresIdentityTypeCheck {
    fn name(&self) -> &'static str {
        "RequiresIdentityTypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[KIND]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(RequiresIdentityTypeVisitor)
    }
}

struct RequiresIdentityTypeVisitor;

impl SemanticVisitor for RequiresIdentityTypeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        use SyntaxKind::*;
        &[
            CLASS_DECL,
            INTERFACE_DECL,
            ENUM_DECL,
            RECORD_DECL,
            METHOD_DECL,
            CONSTRUCTOR_DECL,
            FIELD_DECL,
            LOCAL_VAR_DECL,
            PARAM,
            FOR_EACH_STMT,
            CAST_EXPR,
            TYPE_PATTERN,
            NEW_EXPR,
            CALL_EXPR,
            METHOD_REF_EXPR,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !cx.check_enabled(KIND) {
            return;
        }
        vlie_runtime::counters::record_check(KIND);
        let mut site = Site { cx, out };
        use SyntaxKind::*;
        match node.kind() {
            CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL => site.class(node),
            METHOD_DECL | CONSTRUCTOR_DECL => site.method(node),
            // A field and a local variable declare one variable per
            // declarator, each with the declared type.
            FIELD_DECL | LOCAL_VAR_DECL => {
                let declarators = node
                    .children()
                    .filter(|c| c.kind() == DECLARATOR)
                    .count()
                    .max(1);
                site.variable(node, declarators);
            }
            PARAM | FOR_EACH_STMT => site.variable(node, 1),
            CAST_EXPR => {
                for ty in type_children(node) {
                    site.check(&ty, None);
                }
            }
            // A binding pattern, never a type test with no variable.
            TYPE_PATTERN if node.children().any(|c| c.kind() == NAME) => {
                if let Some(ty) = type_children(node).next() {
                    site.check(&ty, None);
                }
            }
            NEW_EXPR => site.creation(node),
            CALL_EXPR | METHOD_REF_EXPR => site.type_arguments(node),
            _ => {}
        }
    }
}

/// The checks of one visited node, and where they report.
struct Site<'a, 'db> {
    cx: &'a SemanticContext<'db>,
    out: &'a mut Vec<Diagnostic>,
}

impl Site<'_, '_> {
    /// Reports the written type `ty` when it gives a value-based class to a
    /// type parameter that requires identity, at javac's position for it,
    /// with its suppression decided at `scope` when javac reads the type in
    /// an environment outside the declaration that writes it.
    fn check(&mut self, ty: &SyntaxNode, scope: Option<rowan::TextSize>) {
        self.check_repeated(ty, scope, 1);
    }

    // javac can attribute one written type several times. Resolve it once
    // and preserve the number and order of its reports.
    fn check_repeated(&mut self, ty: &SyntaxNode, scope: Option<rowan::TextSize>, count: usize) {
        let Some(found) = expects_identity(self.cx, ty, &mut FxHashSet::default()) else {
            return;
        };
        self.report(
            ty,
            vlie_parse_queries::positioning::javac_expression_position(ty),
            found,
            scope,
            count,
        );
    }

    fn report(
        &mut self,
        node: &SyntaxNode,
        at: rowan::TextSize,
        found: SmolStr,
        scope: Option<rowan::TextSize>,
        count: usize,
    ) {
        let root = self.cx.cst_root();
        let range = vlie_parse_queries::positioning::significant_range(&root, node.text_range());
        let mut diagnostic = Diagnostic::with_args(KIND, range, [found]).with_reported_at(at);
        if let Some(scope) = scope {
            diagnostic = diagnostic.with_suppression_at(scope);
        }
        self.out.extend(std::iter::repeat_n(diagnostic, count));
    }

    /// A class's written supertypes, which javac checks unless the class
    /// extends `Object`, and its type parameters, in the class's own lint
    /// (`Attr.attribClass`). A record's components are checked as the
    /// fields they declare, and again for a compact constructor, whose
    /// parameters javac checks as written by the component.
    fn class(&mut self, class: &SyntaxNode) {
        for clause in class.children().filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::SUPER_CLASS | SyntaxKind::IMPLEMENTS_LIST | SyntaxKind::EXTENDS_LIST
            )
        }) {
            for ty in type_children(&clause) {
                self.check(&ty, None);
            }
        }
        self.type_parameters(class, None);
        if class.kind() == SyntaxKind::RECORD_DECL {
            let compact = class
                .children()
                .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
                .is_some_and(|body| {
                    body.children().any(|m| {
                        m.kind() == SyntaxKind::CONSTRUCTOR_DECL
                            && !m.children().any(|c| c.kind() == SyntaxKind::PARAM_LIST)
                    })
                });
            let Some(header) = class
                .children()
                .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
            else {
                return;
            };
            let scope = Some(header.text_range().start());
            for component in header
                .children()
                .filter(|c| c.kind() == SyntaxKind::RECORD_COMPONENT)
            {
                if let Some(ty) = type_children(&component).next() {
                    self.check_repeated(&ty, scope, 1 + usize::from(compact));
                }
            }
        }
    }

    /// A method's type parameters and return type, which javac checks in
    /// the enclosing class's lint (`Attr.visitMethodDef`).
    fn method(&mut self, method: &SyntaxNode) {
        let scope = container_start(method);
        self.type_parameters(method, scope);
        if let Some(ret) = type_children(method).next()
            && !is_void(&ret)
        {
            self.check(&ret, scope);
        }
    }

    /// Each type parameter of `decl`: one with a single bound is a type
    /// variable bounded by it, reported at its name; the bounds of one with
    /// several form an intersection javac attributes as a class extending
    /// and implementing them, each reported where it is written
    /// (`Attr.checkIntersection`).
    fn type_parameters(&mut self, decl: &SyntaxNode, scope: Option<rowan::TextSize>) {
        let Some(list) = decl
            .children()
            .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        else {
            return;
        };
        for param in list
            .children()
            .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
        {
            let bounds: Vec<SyntaxNode> = param
                .children()
                .filter(|c| c.kind() == SyntaxKind::TYPE_BOUND)
                .flat_map(|b| type_children(&b))
                .collect();
            match bounds.as_slice() {
                [] => {}
                [bound] => {
                    let mut seen = FxHashSet::default();
                    seen.insert(param.clone());
                    if let Some(found) = expects_identity(self.cx, bound, &mut seen)
                        && let Some(name) = param.children().find(|c| c.kind() == SyntaxKind::NAME)
                    {
                        let at = vlie_parse_queries::positioning::significant_range(
                            &self.cx.cst_root(),
                            name.text_range(),
                        )
                        .start();
                        self.report(&name, at, found, scope, 1);
                    }
                }
                several => {
                    for bound in several {
                        self.check(bound, scope);
                    }
                }
            }
        }
    }

    /// A variable's written type, in the lint around the declaration
    /// (`Attr.visitVarDef`). A `var` or a lambda parameter with no type is
    /// inferred, which the body inference post-pass reads.
    fn variable(&mut self, decl: &SyntaxNode, count: usize) {
        if let Some(ty) = type_children(decl).next() {
            self.check_repeated(&ty, container_start(decl), count);
        }
    }

    /// A class instance creation's written class type, read again as the
    /// type an anonymous class extends or implements, and its constructor's
    /// explicit type arguments (`Attr.visitNewClass`). A diamond's type is
    /// inferred, which the body inference post-pass reads.
    fn creation(&mut self, new: &SyntaxNode) {
        self.type_arguments(new);
        let Some(class_type) = new.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE) else {
            return;
        };
        let diamond = class_type
            .children()
            .filter(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
            .last()
            .is_some_and(|l| !l.children().any(|c| c.kind() == SyntaxKind::TYPE_ARG));
        if diamond {
            return;
        }
        let anonymous = new.children().any(|c| c.kind() == SyntaxKind::CLASS_BODY);
        self.check_repeated(&class_type, None, 1 + usize::from(anonymous));
    }

    /// The explicit type arguments of a call, a creation's constructor or a
    /// method reference (`Check.checkIfTypeParamsRequiresIdentity`).
    fn type_arguments(&mut self, node: &SyntaxNode) {
        let Some(list) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
        else {
            return;
        };
        for arg in list.children().filter(|c| c.kind() == SyntaxKind::TYPE_ARG) {
            if let Some(ty) = arg.children().next() {
                self.check(&ty, None);
            }
        }
    }
}

/// The type nodes directly under `node`, in source order.
fn type_children(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> + use<> {
    node.children().filter(|c| {
        matches!(
            c.kind(),
            SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE | SyntaxKind::PRIMITIVE_TYPE
        )
    })
}

fn is_void(ty: &SyntaxNode) -> bool {
    ty.kind() == SyntaxKind::PRIMITIVE_TYPE
        && ty
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .any(|t| t.text() == "void")
}

/// Where the suppression of a declaration javac checks in the environment
/// around it is decided: the start of the node that contains it, so the
/// declaration's own `@SuppressWarnings` is outside.
fn container_start(decl: &SyntaxNode) -> Option<rowan::TextSize> {
    decl.parent()
        .and_then(|p| p.first_token())
        .map(|t| t.text_range().start())
}

/// The value-based class the written type `ty` gives a type parameter that
/// requires identity, named as written, read as javac's
/// `RequiresIdentityVisitor` reads the type it attributes. `seen` holds the
/// type parameters whose bounds are being read, so a bound that names its
/// own variable ends.
fn expects_identity(
    cx: &SemanticContext<'_>,
    ty: &SyntaxNode,
    seen: &mut FxHashSet<SyntaxNode>,
) -> Option<SmolStr> {
    let mut pending = vec![ty.clone()];
    while let Some(ty) = pending.pop() {
        match ty.kind() {
            SyntaxKind::ARRAY_TYPE | SyntaxKind::WILDCARD_TYPE => {
                pending.extend(type_children(&ty).next());
            }
            SyntaxKind::CLASS_TYPE => {
                if let Some(found) = class_type(cx, &ty, seen, &mut pending) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

fn class_type(
    cx: &SemanticContext<'_>,
    ty: &SyntaxNode,
    seen: &mut FxHashSet<SyntaxNode>,
    pending: &mut Vec<SyntaxNode>,
) -> Option<SmolStr> {
    if let Some(param) = type_variable(cx, ty) {
        // javac reads a type variable's upper bound: its one bound, as an
        // intersection of several has no arguments of its own.
        if !seen.insert(param.clone()) {
            return None;
        }
        let mut bounds = param
            .children()
            .filter(|c| c.kind() == SyntaxKind::TYPE_BOUND)
            .flat_map(|b| type_children(&b));
        if let (Some(bound), None) = (bounds.next(), bounds.next()) {
            pending.push(bound);
        }
        return None;
    }
    let db = cx.db();
    let class = cx.resolve_type_ref_at(ty, &vlie_item_tree::java_type_ref(ty))?;
    // Each segment's argument list, from the last segment, whose class the
    // type names, outward through the classes enclosing it.
    let mut lists: Vec<Option<SyntaxNode>> = Vec::new();
    for child in ty.children() {
        match child.kind() {
            SyntaxKind::NAME_REF => lists.push(None),
            SyntaxKind::TYPE_ARG_LIST => {
                if let Some(last) = lists.last_mut() {
                    *last = Some(child);
                }
            }
            _ => {}
        }
    }
    let mut owner: Option<TypeId<'_>> = Some(class);
    let first = pending.len();
    for list in lists.iter().rev() {
        let Some(current) = owner else {
            break;
        };
        if let Some(list) = list {
            let args = list
                .children()
                .filter(|c| c.kind() == SyntaxKind::TYPE_ARG)
                .filter_map(|a| a.children().next());
            for (index, arg) in args.enumerate() {
                if let Some(found) = value_based_argument(cx, &arg)
                    && vlie_inference_bodies::identity::type_param_requires_identity(
                        db,
                        cx.view(),
                        current,
                        index,
                    )
                {
                    return Some(found);
                }
                pending.push(arg);
            }
        }
        owner = vlie_declaration_index::enclosing_class_type_id_in(db, cx.view(), current);
    }
    // Visit this application's arguments before older siblings, in the
    // same order as the direct argument checks above.
    pending[first..].reverse();
    None
}

/// The written type argument `arg` when it names a value-based class, as
/// written; never a wildcard, an array or a type variable.
fn value_based_argument(cx: &SemanticContext<'_>, arg: &SyntaxNode) -> Option<SmolStr> {
    if arg.kind() != SyntaxKind::CLASS_TYPE || type_variable(cx, arg).is_some() {
        return None;
    }
    let class = cx.resolve_type_ref_at(arg, &vlie_item_tree::java_type_ref(arg))?;
    vlie_inference_bodies::identity::is_value_based(cx.db(), cx.view(), class).then(|| {
        let root = cx.cst_root();
        let range = vlie_parse_queries::positioning::significant_range(&root, arg.text_range());
        SmolStr::new(root.text().slice(range).to_string())
    })
}

/// The type parameter declaration the class type `ty` names, when it is a
/// simple name with no arguments that denotes a type variable.
fn type_variable(cx: &SemanticContext<'_>, ty: &SyntaxNode) -> Option<SyntaxNode> {
    let type_ref = vlie_item_tree::java_type_ref(ty);
    let vlie_item_tree::TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = type_ref.unannotated()
    else {
        return None;
    };
    if !qualifier.is_empty() || !type_args.is_empty() {
        return None;
    }
    match type_name_at(cx.db(), &cx.import_map(), ty, name.as_str()) {
        TypeNameAt::TypeVar(var) => Some(var.declaration),
        TypeNameAt::LocalType | TypeNameAt::Other => None,
    }
}
