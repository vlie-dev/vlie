// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Initialization and construction rules (theme `EJ24`) that read the
//! resolutions inference records: field references in an initializer (J24001)
//! and member uses in a constructor's early construction context (J24002).

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{FunctionLoc, InnerClass, InnerMember};
use vlie_item_tree::{ClassKind, MemberItem, Modifiers};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, TypeId};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_declarations_java::construction::{
    class_body, ctor_body, early_construction_context,
};
use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;

/// J24001 for a field read before its declaration or in its own initializer.
pub struct IllegalFieldReferenceCheck;

impl HirFileCheck for IllegalFieldReferenceCheck {
    fn name(&self) -> &'static str {
        "IllegalFieldReferenceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::IllegalFieldReference]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let tree = vlie_item_tree::queries::item_tree(db, cx.file());
        let initializers = cx
            .functions()
            .into_iter()
            .filter(|&func| vlie_hir_queries::is_initializer(db, func));
        for func in vlie_hir_queries::file_field_initializers(db, cx.file())
            .into_iter()
            .chain(initializers)
        {
            if let Some(step) = func.inner_step(db) {
                let Some(owner) = vlie_hir_queries::inner_class_type_id(db, func) else {
                    continue;
                };
                let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) else {
                    continue;
                };
                let parent = vlie_hir_queries::function_body(db, func.parent(db));
                let (bodies, kind) = match step.class {
                    InnerClass::Local(index) => {
                        let Some(class) = parent.body.local_classes.get(index as usize) else {
                            continue;
                        };
                        (&class.bodies, class.kind)
                    }
                    InnerClass::Anonymous(index) => {
                        let Some(class) = parent.body.anonymous_classes.get(index as usize) else {
                            continue;
                        };
                        (&class.bodies, ClassKind::Class)
                    }
                };
                if let Some(own) = inner_initializer_index(bodies, &members, step.member) {
                    initializer_forward_references(
                        db,
                        func,
                        &InitializerContext {
                            owner,
                            members: &members,
                            own,
                            kind,
                        },
                        out,
                    );
                }
            } else if let Some((loc, own)) = func.item_loc(db).zip(func.member(db))
                && let Some(class) = vlie_declaration_index::navigate_class_item(tree, loc)
            {
                let fqn = vlie_declaration_index::compute_fqn(func.file(db), tree, loc);
                let owner = TypeId::new(db, vlie_salsa::DeclOrigin::Source(func.file(db)), fqn);
                initializer_forward_references(
                    db,
                    func,
                    &InitializerContext {
                        owner,
                        members: &class.members,
                        own: own as usize,
                        kind: class.kind,
                    },
                    out,
                );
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

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::ReferenceBeforeConstructorCalled]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        for node in cx
            .cst_root()
            .descendants()
            .filter(|n| matches!(n.kind(), SyntaxKind::CLASS_DECL | SyntaxKind::ENUM_DECL))
        {
            let Some(body) = class_body(&node) else {
                continue;
            };
            let Some(class) =
                vlie_analysis_semantic_context::semantic::common::declared_class(cx, &node)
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

/// The static or instance initialization context of a declared member.
fn initializer_static(member: &MemberItem) -> Option<bool> {
    match member {
        MemberItem::Field(field) => Some(field.modifiers.contains(Modifiers::STATIC)),
        MemberItem::EnumConstant(_) => Some(true),
        MemberItem::Initializer(initializer) => Some(initializer.is_static),
        _ => None,
    }
}

/// Inner bodies index fields and initializer blocks separately. Translate
/// those indices to the declaration order used by resolved member IDs.
fn inner_initializer_index(
    bodies: &vlie_hir_queries::InnerBodies,
    members: &[MemberItem],
    member: InnerMember,
) -> Option<usize> {
    match member {
        InnerMember::Field(index) => {
            let field = bodies.fields.get(index as usize)?;
            let ordinal = bodies.fields[..index as usize]
                .iter()
                .filter(|earlier| {
                    earlier.name == field.name && earlier.cst_ptr.kind() == field.cst_ptr.kind()
                })
                .count();
            members
                .iter()
                .enumerate()
                .filter(|(_, member)| match member {
                    MemberItem::Field(item) => {
                        field.cst_ptr.kind() == SyntaxKind::FIELD_DECL
                            && item.name.as_str() == field.name.as_str()
                    }
                    MemberItem::EnumConstant(item) => {
                        field.cst_ptr.kind() == SyntaxKind::ENUM_CONSTANT
                            && item.name.as_str() == field.name.as_str()
                    }
                    _ => false,
                })
                .nth(ordinal)
                .map(|(index, _)| index)
        }
        InnerMember::Initializer(index) => members
            .iter()
            .enumerate()
            .filter(|(_, member)| matches!(member, MemberItem::Initializer(_)))
            .nth(index as usize)
            .map(|(index, _)| index),
        _ => None,
    }
}

/// The declaring class and the initializer's position in its member order.
struct InitializerContext<'a, 'db> {
    owner: TypeId<'db>,
    members: &'a [MemberItem],
    own: usize,
    kind: ClassKind,
}

/// JLS 8.3.3 and javac's `Attr.checkInit`: a resolved field of the same
/// class and initialization kind must precede the initializer. Simple
/// assignment targets are exempt; qualified references are errors only
/// for static non-constant enum fields.
fn initializer_forward_references<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    context: &InitializerContext<'_, 'db>,
    out: &mut Vec<Diagnostic>,
) {
    use vlie_hir_queries::{DefKind, Expr};
    let &InitializerContext {
        owner,
        members,
        own,
        kind,
    } = context;
    let Some(is_static) = members.get(own).and_then(initializer_static) else {
        return;
    };
    let bwsm = vlie_hir_queries::function_body(db, func);
    let body_base = vlie_hir_queries::body_base_offset(db, func);
    let inference = vlie_inference_bodies::inference(db, func);
    let assigned: rustc_hash::FxHashSet<_> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, expr)| match expr {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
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
        if member.owner != owner || (member.index as usize) < own {
            continue;
        }
        let Some(field) = members.get(member.index as usize) else {
            continue;
        };
        if initializer_static(field) != Some(is_static) {
            continue;
        }
        if !simple
            && (kind != ClassKind::Enum
                || !is_static
                || vlie_name_resolution::constant::field_constant(
                    db,
                    func.file(db),
                    owner,
                    member.index,
                )
                .is_some())
        {
            continue;
        }
        let Some(ptr) = bwsm.source_map.expr_source(id).and_then(|p| p.as_ref()) else {
            continue;
        };
        // The enclosing body also stores annotation values of local types,
        // including member types registered inside anonymous classes. Their
        // declaration sites are separate initialization contexts. Keep the
        // other annotation values: javac checks local variable and lambda
        // parameter annotations in the enclosing initializer's context.
        if bwsm
            .body
            .local_classes
            .iter()
            .any(|class| class.declaration_site.contains_pointer_in_body(ptr))
        {
            continue;
        }
        let range = ptr.file_range(body_base);
        out.push(Diagnostic::with_args(
            DiagnosticKind::IllegalFieldReference,
            range,
            [name],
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
    use vlie_hir_queries::Expr;
    let db = cx.db();
    let Some(func) = cx.functions().into_iter().find(|f| {
        let bwsm = vlie_hir_queries::function_body(db, *f);
        bwsm.body
            .body_expr
            .and_then(|e| bwsm.source_map.expr_source(e).cloned().flatten())
            .is_some_and(|p| {
                p.file_range(vlie_hir_queries::body_base_offset(db, *f)) == block.text_range()
            })
    }) else {
        return;
    };
    let bwsm = vlie_hir_queries::function_body(db, func);
    let body_base = vlie_hir_queries::body_base_offset(db, func);
    let inference = vlie_inference_bodies::inference(db, func);
    let fim = cx.import_map();
    let root = cx.cst_root();
    let assigned: rustc_hash::FxHashSet<vlie_hir_queries::ExprId<'_>> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    let mut checker = vlie_inference_bodies::SubtypeChecker::new(db, cx.view());
    let applied = |tid| {
        vlie_type_model::Type::new(
            db,
            vlie_type_model::TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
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
                matches!(
                    m.kind,
                    vlie_declaration_types::MemberDeclKind::Method { .. }
                )
            } else {
                matches!(m.kind, vlie_declaration_types::MemberDeclKind::Field { .. })
            };
            kind_matches
                && !m.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
                // Private members are not inherited (JLS 8.2); a private
                // member selected in an enclosing class uses that instance.
                && (owner == class || m.visibility != vlie_item_tree::Visibility::Private)
        })
    };
    for (expr_id, expr) in bwsm.body.exprs.iter() {
        let Some(range) = bwsm
            .source_map
            .expr_source(expr_id)
            .and_then(|p| p.as_ref())
            .map(|p| p.file_range(body_base))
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
                    && !decl
                        .modifiers(db)
                        .contains(vlie_item_tree::Modifiers::STATIC)
                    && matches!(
                        tid.origin(db),
                        vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode
                    )
                    && vlie_declaration_index::enclosing_class_type_id_in(db, cx.view(), tid)
                        .is_some_and(&mut is_self)
            });
            if inner_of_this && let Some(at) = token_range("new") {
                let name = match type_ref.unannotated() {
                    vlie_item_tree::TypeRef::Named { name, .. } => SmolStr::new(name.as_str()),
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
            let vlie_hir_queries::DefKind::Function(member) = &def.kind else {
                continue;
            };
            (member.owner, member.index)
        } else {
            let resolved = vlie_inference_bodies::resolve_name_in_body(
                db,
                &fim,
                func,
                &bwsm,
                scope,
                name.as_str(),
                vlie_name_resolution::Namespace::Value,
                &vlie_inference_bodies::InferredFacts,
            );
            let Some(&vlie_name_resolution::ResolvedName::Member {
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
