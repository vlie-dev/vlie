// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Initialization and construction rules (theme `EJ24`) that read the
//! resolutions inference records: a name or call in an enum constant's
//! arguments (J24001) or in a constructor's early construction context
//! (J24002) is decided by what it resolves to.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;

use crate::hir::HirFileCheck;
use crate::semantic::SemanticContext;
use crate::semantic::java::construction::{class_body, ctor_body, early_construction_context};

/// J24001 for a read in an enum constant's arguments of a static field its
/// enum initializes at or after the constant.
pub struct EnumConstantForwardReferenceCheck;

impl HirFileCheck for EnumConstantForwardReferenceCheck {
    fn name(&self) -> &'static str {
        "EnumConstantForwardReferenceCheck"
    }

    fn kinds(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::IllegalFieldReference]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        for func in vlie_hir::file_field_initializers(db, cx.file()) {
            if vlie_hir::is_enum_constant(db, func) {
                enum_constant_forward_references(cx, func, out);
            }
        }
    }
}

/// J24002 for a use of the instance under construction in a constructor's
/// early construction context that names one of its members.
pub struct EarlyInstanceMemberUseCheck;

impl HirFileCheck for EarlyInstanceMemberUseCheck {
    fn name(&self) -> &'static str {
        "EarlyInstanceMemberUseCheck"
    }

    fn kinds(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::ReferenceBeforeConstructorCalled]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let fim = cx.import_map();
        for node in cx
            .cst_root()
            .descendants()
            .filter(|n| matches!(n.kind(), SyntaxKind::CLASS_DECL | SyntaxKind::ENUM_DECL))
        {
            let Some(body) = class_body(&node) else {
                continue;
            };
            let Some(class) = crate::semantic::common::qualified_class_ref(&node)
                .and_then(|r| vlie_resolve::resolve_type_ref_to_id(db, &fim, &r))
            else {
                continue;
            };
            for ctor in body
                .children()
                .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
            {
                let Some(block) = ctor_body(&ctor) else {
                    continue;
                };
                let Some((_, early)) = early_construction_context(&block) else {
                    continue;
                };
                let ranges: Vec<rowan::TextRange> = early.iter().map(|n| n.text_range()).collect();
                early_instance_member_uses(cx, class, &block, &ranges, out);
            }
        }
    }
}

/// J24001 for each read, in the arguments of the enum constant whose body is
/// `func`, of a static field of its enum that the constant doesn't follow:
/// a later constant, a static field, which the constants all precede, or the
/// constant itself (JLS 8.3.3, 8.9.2). A constant is a static field its
/// enum initializes in order, so javac's `Attr.checkInit` reports such a
/// read by simple name, and by a qualified name only when the field isn't a
/// constant variable (`isStaticEnumField`), as `E.COUNT` and not `E.LIMIT`
/// for a `static final int LIMIT = 3`. A constant's class body is a class of
/// its own, whose bodies these rules don't reach.
fn enum_constant_forward_references<'db>(
    cx: &SemanticContext<'db>,
    func: vlie_hir::FunctionLoc<'db>,
    out: &mut Vec<Diagnostic>,
) {
    use vlie_hir::{DefKind, Expr};
    let db = cx.db();
    let file_id = func.file(db);
    // An enum constant's creation is a member's body.
    let (Some(loc), Some(own)) = (func.item_loc(db), func.member(db)) else {
        return;
    };
    let tree = vlie_def::queries::item_tree(db, cx.file());
    let fqn = vlie_def::compute_fqn(file_id, tree, loc);
    let enum_class = vlie_salsa::TypeId::new(db, vlie_salsa::DeclOrigin::Source(file_id), fqn);
    let bwsm = vlie_hir::function_body(db, func);
    let inference = vlie_infer::inference(db, func);
    let assigned: Vec<vlie_hir::ExprId<'db>> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    let decl = cx.type_decl(enum_class);
    for (id, expr) in bwsm.body.exprs.iter() {
        if assigned.contains(&id) {
            continue;
        }
        let (resolution, simple, name) = match expr {
            Expr::Path(path) => (
                inference.path_resolutions.get(id),
                path.segments.len() == 1,
                path.segments.last().cloned(),
            ),
            Expr::FieldAccess { name, .. } => (
                inference.field_resolutions.get(id),
                false,
                Some(name.clone()),
            ),
            _ => continue,
        };
        let (Some(def), Some(name)) = (resolution, name) else {
            continue;
        };
        let DefKind::Field(member) = def.kind else {
            continue;
        };
        if member.owner != enum_class || member.index < own {
            continue;
        }
        let Some(field) = decl.member(db, member.index) else {
            continue;
        };
        let is_constant_entry = matches!(field.kind, vlie_def::MemberDeclKind::EnumConstant { .. });
        if !is_constant_entry && !field.modifiers.contains(vlie_def::Modifiers::STATIC) {
            continue;
        }
        if !simple
            && !is_constant_entry
            && vlie_resolve::constant::field_constant(db, file_id, enum_class, member.index)
                .is_some()
        {
            continue;
        }
        let Some(range) = bwsm
            .source_map
            .expr_map_back
            .get(id)
            .and_then(|p| p.as_ref())
            .map(|p| p.range)
        else {
            continue;
        };
        out.push(Diagnostic::with_args(
            DiagnosticKind::IllegalFieldReference,
            range,
            [SmolStr::new(name.as_str())],
        ));
    }
}

/// J24002 for each expression of the constructor whose body is `block`, lying
/// in `ranges`, that uses the instance under construction through one of its
/// members (JLS 8.8.7.1): a name read that resolves to an instance field of
/// `class` or a supertype, an unqualified call that resolves to an instance
/// method of one, and the creation of an inner class whose enclosing instance
/// is the one under construction. A parameter or local named like a field is
/// no such use, and assigning a field is J24003's concern.
fn early_instance_member_uses<'db>(
    cx: &SemanticContext<'db>,
    class: vlie_salsa::TypeId<'db>,
    block: &SyntaxNode,
    ranges: &[rowan::TextRange],
    out: &mut Vec<Diagnostic>,
) {
    use vlie_hir::Expr;
    let db = cx.db();
    let Some(func) = cx.functions().into_iter().find(|f| {
        let bwsm = vlie_hir::function_body(db, *f);
        bwsm.body
            .body_expr
            .and_then(|e| bwsm.source_map.expr_map_back.get(e).cloned().flatten())
            .is_some_and(|p| p.range == block.text_range())
    }) else {
        return;
    };
    let bwsm = vlie_hir::function_body(db, func);
    let inference = vlie_infer::inference(db, func);
    let fim = cx.import_map();
    let root = cx.cst_root();
    let assigned: Vec<vlie_hir::ExprId<'_>> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    let mut checker = vlie_infer::SubtypeChecker::new(db, cx.view());
    let applied = |tid| {
        vlie_types::Type::new(
            db,
            vlie_types::TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        )
    };
    // Whether `owner` is `class` or one of its supertypes, whose instance
    // members are the instance under construction's.
    let mut is_self = |owner: vlie_salsa::TypeId<'db>| {
        owner == class || checker.is_subtype(applied(class), applied(owner))
    };
    // Whether `owner`'s member `index` is an instance field or method.
    let is_instance_member = |owner: vlie_salsa::TypeId<'db>, index: u32, method: bool| {
        if !matches!(
            owner.origin(db),
            vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode
        ) {
            return false;
        }
        cx.type_decl(owner).member(db, index).is_some_and(|m| {
            let kind_matches = if method {
                matches!(m.kind, vlie_def::MemberDeclKind::Method { .. })
            } else {
                matches!(m.kind, vlie_def::MemberDeclKind::Field { .. })
            };
            kind_matches
                && !m.modifiers.contains(vlie_def::Modifiers::STATIC)
                // Private members are not inherited (JLS 8.2); a private
                // member selected in an enclosing class uses that instance.
                && (owner == class || m.visibility != vlie_def::Visibility::Private)
        })
    };
    for (expr_id, expr) in bwsm.body.exprs.iter() {
        let Some(range) = bwsm
            .source_map
            .expr_map_back
            .get(expr_id)
            .and_then(|p| p.as_ref())
            .map(|p| p.range)
        else {
            continue;
        };
        if !ranges.iter().any(|r| r.contains_range(range)) {
            continue;
        }
        let scope = bwsm
            .scopes
            .expr_scopes
            .get(&expr_id)
            .copied()
            .unwrap_or(bwsm.scopes.root);
        // The first token of `range` spelling `text`: a node's range starts at
        // its leading trivia.
        let token_range = |text: &str| {
            let node = match root.covering_element(range) {
                rowan::NodeOrToken::Node(n) => n,
                rowan::NodeOrToken::Token(t) => t.parent()?,
            };
            node.descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.text() == text && range.contains_range(t.text_range()))
                .map(|t| t.text_range())
        };
        // An inner class created with no explicit outer instance takes the
        // instance under construction as its enclosing one (JLS 15.9.2).
        if let Expr::New {
            type_ref,
            outer: None,
            ..
        } = expr
        {
            let created = cx.resolve_type_ref_at(block, type_ref);
            let inner_of_this = created.is_some_and(|tid| {
                let decl = cx.type_decl(tid);
                decl.kind(db).is_class_like()
                    && !decl.modifiers(db).contains(vlie_def::Modifiers::STATIC)
                    && matches!(
                        tid.origin(db),
                        vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode
                    )
                    && vlie_def::enclosing_class_type_id_in(db, cx.view(), tid)
                        .is_some_and(&mut is_self)
            });
            if inner_of_this && let Some(at) = token_range("new") {
                let name = match type_ref.unannotated() {
                    vlie_def::TypeRef::Named { name, .. } => SmolStr::new(name.as_str()),
                    _ => SmolStr::new("new"),
                };
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ReferenceBeforeConstructorCalled,
                    at,
                    [name],
                ));
            }
            continue;
        }
        let (name, method) = match expr {
            Expr::Path(path) if path.segments.len() == 1 && !assigned.contains(&expr_id) => {
                (path.segments[0].clone(), false)
            }
            Expr::Call {
                receiver: None,
                method_name,
                ..
            } => (method_name.clone(), true),
            _ => continue,
        };
        // A call uses the method overload resolution selected, so a static
        // overload beside an instance one of the name is no use of the
        // instance (JLS 15.12.3), as error-prone's `this(canonicalName(..))`
        // calls the static `canonicalName(String, BugPattern)`.
        let (owner, member_index) = if method {
            let Some(def) = inference.call_resolutions.get(expr_id) else {
                continue;
            };
            let vlie_hir::DefKind::Function(member) = &def.kind else {
                continue;
            };
            (member.owner, member.index)
        } else {
            let resolved = vlie_resolve::resolve_name_in_body(
                db,
                &fim,
                func,
                &bwsm,
                scope,
                name.as_str(),
                vlie_resolve::Namespace::Value,
                &vlie_infer::InferredSupertypes,
            );
            let Some(&vlie_resolve::ResolvedName::Member {
                owner,
                member_index,
            }) = resolved.first()
            else {
                continue;
            };
            (owner, member_index)
        };
        if is_instance_member(owner, member_index, method)
            && is_self(owner)
            && let Some(at) = token_range(name.as_str())
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ReferenceBeforeConstructorCalled,
                at,
                [name],
            ));
        }
    }
}
