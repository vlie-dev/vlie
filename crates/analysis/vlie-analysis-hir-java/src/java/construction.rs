// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Initialization and construction rules (theme `EJ24`) that read the
//! resolutions inference records: field references in an initializer
//! (J24001, J24012, J24015), static enum references (J24013), member uses in a
//! constructor's early construction context (J24002, J24003), recursive
//! constructor delegation (J24004), and non-denotable enclosing types (J07018).

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{FunctionLoc, InnerClass, InnerMember};
use vlie_item_tree::{ClassKind, MemberItem, Modifiers};
use vlie_salsa::{Db, TypeId};
use vlie_syntax_kind::SyntaxKind;

mod constructors;
pub(super) use self::constructors::{EarlyInstanceMemberUseCheck, RecursiveConstructorCheck};

/// Field reads before their declaration or in their own initializer:
/// J24001 for illegal references, J24012 and J24015 for qualified reads
/// with javac’s hidden warning option enabled.
pub(super) struct IllegalFieldReferenceCheck;

impl HirFileCheck for IllegalFieldReferenceCheck {
    fn name(&self) -> &'static str {
        "IllegalFieldReferenceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::IllegalFieldReference,
            DiagnosticKind::QualifiedForwardReference,
            DiagnosticKind::QualifiedSelfReference,
        ]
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
                        cx,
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
                    cx,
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
/// assignment targets are exempt; qualified references are errors for
/// static non-constant enum fields and optional warnings elsewhere.
fn initializer_forward_references<'db>(
    cx: &SemanticContext<'db>,
    func: FunctionLoc<'db>,
    context: &InitializerContext<'_, 'db>,
    out: &mut Vec<Diagnostic>,
) {
    use vlie_hir_queries::{DefKind, Expr};
    let db = cx.db();
    let forward = cx.check_enabled(DiagnosticKind::QualifiedForwardReference);
    let own_warning = cx.check_enabled(DiagnosticKind::QualifiedSelfReference);
    if forward {
        vlie_runtime::counters::record_check(DiagnosticKind::QualifiedForwardReference);
    }
    if own_warning {
        vlie_runtime::counters::record_check(DiagnosticKind::QualifiedSelfReference);
    }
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
    let assigned: FxHashSet<_> = bwsm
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
        let diagnostic = if simple
            || (kind == ClassKind::Enum
                && is_static
                && vlie_name_resolution::constant::field_constant(
                    db,
                    func.file(db),
                    owner,
                    member.index,
                )
                .is_none())
        {
            DiagnosticKind::IllegalFieldReference
        } else if member.index as usize == own && own_warning {
            DiagnosticKind::QualifiedSelfReference
        } else if member.index as usize > own && forward {
            DiagnosticKind::QualifiedForwardReference
        } else {
            continue;
        };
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
        let range = if diagnostic == DiagnosticKind::IllegalFieldReference {
            ptr.file_range(body_base)
        } else {
            vlie_hir_queries::body_sites(db, func)
                .java
                .member_selection_at(&id, body_base)
                .unwrap_or_else(|| ptr.file_range(body_base))
        };
        out.push(Diagnostic::with_args(diagnostic, range, [name]));
    }
}

/// J24013 — an enum's instance initialization cannot reference static fields
/// of that enum unless they are constant variables (JLS 8.9.2).
pub(super) struct IllegalEnumStaticReferenceCheck;

impl HirFileCheck for IllegalEnumStaticReferenceCheck {
    fn name(&self) -> &'static str {
        "IllegalEnumStaticReferenceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::IllegalEnumStaticReference]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        use vlie_hir_queries::{DefKind, Expr};
        let db = cx.db();
        let tree = vlie_item_tree::queries::item_tree(db, cx.file());
        let mut targets = FxHashMap::default();
        for func in cx
            .functions()
            .into_iter()
            .chain(vlie_hir_queries::file_field_initializers(db, cx.file()))
        {
            let Some(owner) = enum_initializer_owner(db, tree, func) else {
                continue;
            };
            let Some(fields) = targets
                .entry(owner)
                .or_insert_with(|| enum_static_non_constants(db, tree, owner, func.file(db)))
            else {
                continue;
            };
            if fields.is_empty() {
                continue;
            }
            let body = vlie_hir_queries::function_body(db, func);
            let base = vlie_hir_queries::body_base_offset(db, func);
            let inference = vlie_inference_bodies::inference(db, func);
            let sites = vlie_hir_queries::body_sites(db, func);
            for (id, expr) in body.body.exprs.iter() {
                let resolution = match expr {
                    Expr::Path(_) => inference.path_resolutions.get(id),
                    Expr::FieldAccess { .. } => inference.field_resolutions.get(id),
                    _ => continue,
                };
                let Some(DefKind::Field(member)) = resolution.map(|def| def.kind) else {
                    continue;
                };
                if member.owner != owner {
                    continue;
                }
                let Some(name) = fields.get(&member.index) else {
                    continue;
                };
                let Some(ptr) = body.source_map.expr_source(id).and_then(|p| p.as_ref()) else {
                    continue;
                };
                // Annotation values of nested declarations belong to their
                // own declaration context even when lowered in this body.
                if body
                    .body
                    .local_classes
                    .iter()
                    .any(|class| class.declaration_site.contains_pointer_in_body(ptr))
                {
                    continue;
                }
                let range = sites
                    .java
                    .member_selection_at(&id, base)
                    .unwrap_or_else(|| ptr.file_range(base));
                out.push(Diagnostic::with_args(
                    DiagnosticKind::IllegalEnumStaticReference,
                    range,
                    [name.clone()],
                ));
            }
        }
    }
}

/// The enum whose instance initialization `func` performs. A constant's
/// own class body is included, but a different local or anonymous class,
/// a static initializer and an ordinary method each have a separate context.
fn enum_initializer_owner<'db>(
    db: &'db dyn Db,
    tree: &vlie_item_tree::ItemTree,
    func: FunctionLoc<'db>,
) -> Option<TypeId<'db>> {
    let declaring = if let Some(step) = func.inner_step(db) {
        let parent = func.parent(db);
        let body = vlie_hir_queries::function_body(db, parent);
        match step.member {
            InnerMember::Field(_) | InnerMember::Initializer(_)
                if !vlie_hir_queries::is_static_inner_member(db, func) => {}
            InnerMember::Method(index)
                if vlie_hir_queries::inner_method_info(&body.body, step.class, index)
                    .is_some_and(|method| method.is_constructor()) => {}
            _ => return None,
        }
        match step.class {
            InnerClass::Local(index)
                if body.body.local_classes.get(index as usize)?.kind == ClassKind::Enum =>
            {
                return vlie_hir_queries::inner_class_type_id(db, func);
            }
            InnerClass::Anonymous(index)
                if body
                    .body
                    .anonymous_classes
                    .get(index as usize)?
                    .is_enum_constant_body() =>
            {
                parent
            }
            _ => return None,
        }
    } else {
        let member = func.class_member(db, tree)?;
        if !matches!(member, MemberItem::Constructor(_))
            && initializer_static(member) != Some(false)
        {
            return None;
        }
        func
    };
    if declaring.inner_step(db).is_some() {
        // Here the declaring body is the creation of a local enum constant.
        return vlie_hir_queries::inner_class_type_id(db, declaring);
    }
    let loc = declaring.item_loc(db)?;
    let class = vlie_declaration_index::navigate_class_item(tree, loc)?;
    if class.kind != ClassKind::Enum {
        return None;
    }
    let file = declaring.file(db);
    Some(TypeId::new(
        db,
        vlie_salsa::DeclOrigin::Source(file),
        vlie_declaration_index::compute_fqn(file, tree, loc),
    ))
}

/// The enum's static nonconstant fields, indexed by declaration identity.
fn enum_static_non_constants<'db>(
    db: &'db dyn Db,
    tree: &vlie_item_tree::ItemTree,
    owner: TypeId<'db>,
    from: vlie_salsa::FileId,
) -> Option<FxHashMap<u32, SmolStr>> {
    let local_members;
    let members = match owner.origin(db) {
        vlie_salsa::DeclOrigin::Source(_) => {
            let loc = vlie_declaration_index::locate_class_path(tree, &owner.fqn(db).class_path)?;
            &vlie_declaration_index::navigate_class_item(tree, &loc)?.members
        }
        vlie_salsa::DeclOrigin::Local { .. } => {
            local_members = vlie_hir_queries::local_or_anon_members(db, owner)?;
            &local_members
        }
        _ => return None,
    };
    Some(
        members
            .iter()
            .enumerate()
            .filter_map(|(index, member)| {
                let name = match member {
                    MemberItem::EnumConstant(constant) => &constant.name,
                    MemberItem::Field(field)
                        if field.modifiers.contains(Modifiers::STATIC)
                            && vlie_name_resolution::constant::field_constant(
                                db,
                                from,
                                owner,
                                index as u32,
                            )
                            .is_none() =>
                    {
                        &field.name
                    }
                    _ => return None,
                };
                Some((index as u32, SmolStr::new(name.as_str())))
            })
            .collect(),
    )
}

/// J07018: a qualified anonymous class extends a member class of the
/// selected enclosing type. That instantiated enclosing type must be
/// denotable, including its type arguments and its own enclosing types.
pub(super) struct NonDenotableEnclosingTypeCheck;

impl HirFileCheck for NonDenotableEnclosingTypeCheck {
    fn name(&self) -> &'static str {
        "NonDenotableEnclosingTypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::NonDenotableEnclosingType]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        use vlie_hir_queries::Expr;
        use vlie_type_model::TypeKind;
        let db = cx.db();
        for anonymous in vlie_analysis_semantic_context::semantic::anonymous_classes(cx) {
            let Some(creation) = anonymous.creation else {
                continue;
            };
            let body = vlie_hir_queries::function_body(db, anonymous.declaring);
            let Expr::NewAnonymous { outer: Some(_), .. } = &body.body.exprs[creation] else {
                continue;
            };
            let inference = vlie_inference_bodies::inference(db, anonymous.declaring);
            let Some(created) = inference.expr_types.get(creation) else {
                continue;
            };
            let TypeKind::Applied {
                outer: Some(enclosing),
                ..
            } = created.kind(db)
            else {
                continue;
            };
            if enclosing.is_java_denotable(db, |_| None) {
                continue;
            }
            let Some(qualifier) = anonymous
                .declaration
                .children_with_tokens()
                .take_while(|element| element.kind() != SyntaxKind::NEW_KW)
                .find_map(|element| element.into_node())
            else {
                continue;
            };
            let printer = vlie_inference_bodies::TypePrinter::new(db).with_kotlin_style(false);
            out.push(
                Diagnostic::with_args(
                    DiagnosticKind::NonDenotableEnclosingType,
                    qualifier.text_range(),
                    [SmolStr::new(printer.display_type(*enclosing))],
                )
                .with_reported_at(
                    vlie_parse_queries::positioning::javac_expression_position(&qualifier),
                ),
            );
        }
    }
}
