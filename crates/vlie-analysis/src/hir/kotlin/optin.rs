// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K15001 — enforce error-level opt-in markers on resolved Kotlin uses.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_def::{Annotation, ClassViewKey, DeclKind, Item, MemberItem, TypeRef, queries::item_tree};
use vlie_hir::{BindingId, DefKind, Expr, ExprId, HirNode, MemberId, Pat, PatId, Stmt};
use vlie_parser::SyntaxNode;
use vlie_resolve::{FileImportMap, resolve_type_ref_to_id};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};
use vlie_types::TypeKind;

use crate::hir::{HirCheck, HirContext, HirVisitor};

/// K15001 — a resolved use requires an error-level opt-in marker.
pub struct KotlinOptInUsageCheck;

impl HirCheck for KotlinOptInUsageCheck {
    fn name(&self) -> &'static str {
        "KotlinOptInUsageCheck"
    }
    fn kinds(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KOptInUsageError]
    }
    fn visitor(&self) -> Box<dyn HirVisitor> {
        Box::new(KotlinOptInUsageVisitor)
    }
}

struct KotlinOptInUsageVisitor;

impl HirVisitor for KotlinOptInUsageVisitor {
    fn enter<'db>(
        &mut self,
        node: HirNode<'db>,
        cx: &HirContext<'_, 'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        let HirNode::Expr(id) = node else {
            return;
        };
        let use_id = match cx.expr(id) {
            Expr::SafeCall { call, .. } => *call,
            _ => id,
        };
        let target = match cx.expr(use_id) {
            Expr::Call { .. } => cx
                .call_resolution(use_id)
                .or_else(|| cx.inference().constructor_resolution(use_id).copied())
                .or_else(|| cx.path_resolution(use_id)),
            Expr::Path(_) => cx.path_resolution(use_id),
            Expr::FieldAccess { .. } => cx.field_resolution(use_id),
            _ => None,
        };
        let Some(range) = cx.expr_range(id) else {
            return;
        };
        let Some(target) = target else {
            return;
        };
        let db = cx.db();
        let view = ClassViewKey::of_file(db, cx.file().file_id(db));
        let (owner, index) = match target.kind {
            DefKind::Function(m)
            | DefKind::Property(m)
            | DefKind::Field(m)
            | DefKind::Constructor(m) => (m.owner, Some(m.index)),
            DefKind::Type(owner) if matches!(cx.expr(use_id), Expr::Call { .. }) => (owner, None),
            _ => return,
        };
        let decl = vlie_def::type_decl_in(db, view, owner);
        let declaring_fim = match owner.origin(db) {
            DeclOrigin::Source(file) => db
                .lookup_file(file)
                .map(|sf| vlie_resolve::file_import_map(db, sf)),
            _ => None,
        };
        let own = index.and_then(|index| decl.member(db, index));
        let annotations = own.as_ref().map_or(&[][..], |m| m.annotations.as_ref());
        let mut markers = error_markers(db, view, annotations, declaring_fim.as_deref(), owner);
        let class = match target.kind {
            DefKind::Constructor(_) | DefKind::Type(_) => Some(owner),
            _ => dispatch_class(cx, use_id, owner),
        };
        if let Some(class) = class {
            markers.extend(class_markers(db, view, class));
        }
        if markers.is_empty() {
            return;
        }
        let allowed = allowed_markers(cx, view, range);
        let mut reported = FxHashSet::default();
        let name = if matches!(target.kind, DefKind::Constructor(_) | DefKind::Type(_)) {
            owner
                .fqn(db)
                .class_path
                .last()
                .map(|n| SmolStr::new(n.as_str()))
                .unwrap_or_default()
        } else {
            let Some(m) = own else {
                return;
            };
            SmolStr::new(m.name.as_str())
        };
        for marker in markers {
            if !allowed.contains(&marker)
                && !is_compiler_opt_in(db, cx.file(), marker)
                && reported.insert(marker)
            {
                let fqn = marker.fqn(db);
                let marker_name = fqn
                    .class_path
                    .last()
                    .map(|name| SmolStr::new(name.rsplit('$').next().unwrap_or(name.as_str())))
                    .unwrap_or_default();
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KOptInUsageError,
                    range,
                    [name.clone(), marker_name],
                ));
            }
        }
    }

    fn finish(&mut self, _cx: &HirContext<'_, '_>, _out: &mut Vec<Diagnostic>) {
        vlie_common::counters::record_check(DiagnosticKind::KOptInUsageError);
    }
}

/// The class whose own markers a use of a member of `owner` requires: the
/// class of the value the member is called on, which can opt in to what the
/// declaring class requires. `None` for a value of no class type, as of a type
/// parameter, and for one whose type is declared as an alias, which requires
/// nothing. A member called on no value, as one of an object, belongs to
/// `owner` alone, and an implicit receiver is of its class whatever its
/// declaration writes.
fn dispatch_class<'db>(
    cx: &HirContext<'_, 'db>,
    use_id: ExprId<'db>,
    owner: TypeId<'db>,
) -> Option<TypeId<'db>> {
    let db = cx.db();
    let view = ClassViewKey::of_file(db, cx.file().file_id(db));
    let has_member = |class: TypeId<'db>| {
        class == owner || crate::reference_types::all_supertypes(db, view, class).contains(&owner)
    };
    let written = match cx.expr(use_id) {
        Expr::Call { receiver, .. } => *receiver,
        Expr::FieldAccess { receiver, .. } => Some(*receiver),
        _ => None,
    };
    let value = written.filter(|&receiver| {
        !cx.path_resolution(receiver)
            .or_else(|| cx.field_resolution(receiver))
            .is_some_and(|named| matches!(named.kind, DefKind::Type(_)))
    });
    if let Some(value) = value {
        if is_declared_as_alias(cx, value) {
            return None;
        }
        let class = match cx.type_of(value)?.kind(db) {
            TypeKind::Applied { base, .. } => *base,
            _ => return None,
        };
        if has_member(class) {
            return Some(class);
        }
    }
    if written.is_some() && value.is_none() {
        return Some(owner);
    }
    let body = vlie_hir::function_body(db, cx.func());
    let scopes = &body.scopes;
    let scope = scopes
        .expr_scopes
        .get(&use_id)
        .copied()
        .unwrap_or(scopes.root);
    let implicit = vlie_infer::implicit_receivers_at(db, cx.func(), scope)
        .into_iter()
        .filter_map(|receiver| match receiver.kind(db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        })
        .find(|&class| has_member(class));
    Some(implicit.unwrap_or(owner))
}

/// Whether the type of `value` is written as a type alias where it comes
/// from: in the declaration of the member, the parameter or the local that
/// `value` reads, or for a local without a type, in that of its initializer.
/// The compiler keeps the alias in a value's type.
fn is_declared_as_alias<'db>(cx: &HirContext<'_, 'db>, value: ExprId<'db>) -> bool {
    let db = cx.db();
    let mut pending = vec![value];
    let mut seen = FxHashSet::default();
    while let Some(value) = pending.pop() {
        if !seen.insert(value) {
            continue;
        }
        let resolved = cx
            .call_resolution(value)
            .or_else(|| cx.path_resolution(value))
            .or_else(|| cx.field_resolution(value));
        let (file, enclosing, written) = match (cx.expr(value), resolved.map(|def| def.kind)) {
            (Expr::NotNullAssert(inner), _) => {
                pending.push(*inner);
                continue;
            }
            (Expr::SafeCall { call, .. }, _) => {
                pending.push(*call);
                continue;
            }
            (&Expr::LocalRef(binding), _) | (_, Some(DefKind::Local { binding, .. })) => {
                match local_type(cx, binding) {
                    LocalType::Written(written) => (
                        cx.file().file_id(db),
                        vlie_resolve::enclosing_type_ids(db, cx.func()),
                        written,
                    ),
                    LocalType::Of(initializer) => {
                        pending.push(initializer);
                        continue;
                    }
                    LocalType::Unknown => continue,
                }
            }
            (
                _,
                Some(
                    DefKind::Function(member) | DefKind::Property(member) | DefKind::Field(member),
                ),
            ) => {
                let DeclOrigin::Source(file) = member.owner.origin(db) else {
                    continue;
                };
                let Some(written) = written_type(db, file, member) else {
                    continue;
                };
                (
                    file,
                    vlie_def::class_and_enclosing(db, member.owner),
                    written,
                )
            }
            _ => continue,
        };
        if vlie_def::type_alias_in_scope(db, file, &enclosing, &written).is_some() {
            return true;
        }
    }
    false
}

/// The type that the declaration of `member` in the source `file` writes for
/// it: the result of a function, or the type of a property or a field.
fn written_type<'db>(db: &'db dyn Db, file: FileId, member: MemberId<'db>) -> Option<TypeRef> {
    let tree = item_tree(db, db.lookup_file(file)?);
    let index = member.index as usize;
    match vlie_def::class_item_for_fqn(&tree, member.owner.fqn_ref(db)) {
        Some(class) => match class.members.get(index)? {
            MemberItem::Method(function) => function.return_type.clone(),
            MemberItem::Property(property) => property.type_ref.clone(),
            MemberItem::Field(field) => Some(field.type_ref.clone()),
            _ => None,
        },
        None => match tree.items.get(index)? {
            Item::Function(function) => function.return_type.clone(),
            Item::Property(property) => property.type_ref.clone(),
            _ => None,
        },
    }
}

/// Where the type of a local comes from.
enum LocalType<'db> {
    /// It is written in the declaration.
    Written(TypeRef),
    /// It is the type of the initializer.
    Of(ExprId<'db>),
    /// Neither, as for the parameter of a lambda.
    Unknown,
}

fn local_type<'db>(cx: &HirContext<'_, 'db>, binding: BindingId<'db>) -> LocalType<'db> {
    let db = cx.db();
    let body = cx.body();
    let binds = |pat: PatId<'db>| match &body.pats[pat] {
        Pat::Bind { binding: bound, .. } => *bound == binding,
        _ => false,
    };
    if let Some(index) = body.params.iter().position(|&pat| binds(pat)) {
        let tree = item_tree(db, cx.file());
        return cx
            .func()
            .declaration(db, &tree)
            .and_then(|function| Some(function.params.get(index)?.type_ref.clone()))
            .map_or(LocalType::Unknown, LocalType::Written);
    }
    let declared = body.stmts.iter().find_map(|(_, stmt)| match stmt {
        Stmt::Let {
            pat,
            type_ref,
            initializer,
            ..
        } if binds(*pat) => Some((type_ref, initializer)),
        _ => None,
    });
    match declared {
        Some((Some(written), _)) => LocalType::Written(written.clone()),
        Some((None, Some(initializer))) => LocalType::Of(*initializer),
        _ => LocalType::Unknown,
    }
}

/// The error-level experimental markers on the declaration of `class`.
fn class_markers<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Vec<TypeId<'db>> {
    let imports = match class.origin(db) {
        DeclOrigin::Source(file) => db
            .lookup_file(file)
            .map(|sf| vlie_resolve::file_import_map(db, sf)),
        _ => None,
    };
    let annotations = vlie_def::type_decl_in(db, view, class).annotations(db);
    error_markers(db, view, &annotations, imports.as_deref(), class)
}

/// Whether the compilation of `file` accepts `marker` with `-opt-in`.
fn is_compiler_opt_in(db: &dyn Db, file: vlie_salsa::SourceFile, marker: TypeId<'_>) -> bool {
    let Some(options) = vlie_salsa::kotlinc_options_of(db, file.file_id(db)) else {
        return false;
    };
    if options.opt_in.is_empty() {
        return false;
    }
    let name = marker.fqn_ref(db);
    // A nested class of a class file is one segment, `Outer$Inner`.
    let segments: Vec<&str> = std::iter::once(name.package.as_str())
        .filter(|package| !package.is_empty())
        .chain(name.class_path.iter().flat_map(|class| class.split('$')))
        .collect();
    let name = segments.join(".");
    options.opt_in.iter().any(|accepted| *accepted == name)
}

/// Resolve an annotation against its declaring source scope or the qualified
/// binary name recorded in its class file.
fn annotation_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ann: &Annotation,
    declaring_fim: Option<&FileImportMap<'db>>,
    owner: vlie_salsa::TypeId<'db>,
) -> Option<vlie_salsa::TypeId<'db>> {
    if let Some(fim) = declaring_fim {
        let type_ref = TypeRef::Named {
            qualifier: ann.qualifier.clone().unwrap_or_default(),
            name: ann.name.clone(),
            type_args: Box::new([]),
            qualifier_args: Box::default(),
            nullable: vlie_types::Nullability::NotNull,
        };
        if vlie_def::type_decl_in(db, view, owner).is_kotlin_file_facade(db) {
            return resolve_type_ref_to_id(db, fim, &type_ref)
                .map(|marker| vlie_def::canonical_in_view(db, view, marker));
        }
        return vlie_resolve::resolve_type_ref_in_class_in(db, view, owner, &type_ref);
    }
    let package = ann
        .qualifier
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|n| n.as_str())
        .collect::<Vec<_>>()
        .join(".");
    vlie_def::resolve_binary_class(db, view, &package, ann.name.as_str())
}

/// The error-level experimental markers on a resolved declaration.
fn error_markers<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    annotations: &[Annotation],
    declaring_fim: Option<&FileImportMap<'db>>,
    owner: vlie_salsa::TypeId<'db>,
) -> Vec<TypeId<'db>> {
    let mut markers = Vec::new();
    for ann in annotations {
        let Some(marker_tid) = annotation_type(db, view, ann, declaring_fim, owner) else {
            continue;
        };
        let marker_decl = vlie_def::type_decl_in(db, view, marker_tid);
        if marker_decl.kind(db) != DeclKind::AnnotationDecl {
            continue;
        }
        let marker_fim = match marker_tid.origin(db) {
            DeclOrigin::Source(file) => db
                .lookup_file(file)
                .map(|sf| vlie_resolve::file_import_map(db, sf)),
            _ => None,
        };
        let marker_annotations = marker_decl.annotations(db);
        let Some((annotation_index, requires_optin, level_position)) = marker_annotations
            .iter()
            .enumerate()
            .find_map(|(index, a)| {
                let level_position =
                    meta_level_position(db, view, a, marker_fim.as_deref(), marker_tid)?;
                Some((index, a, level_position))
            })
        else {
            continue;
        };
        if optin_level_is_error(
            db,
            &marker_decl,
            annotation_index,
            requires_optin,
            level_position,
        ) {
            markers.push(marker_tid);
        }
    }
    markers
}

/// The positional level parameter of the recognized Kotlin meta-annotation.
/// RequiresOptIn's first positional argument is its message; Experimental
/// names the level first. Binary metadata already gives qualified names.
fn meta_level_position<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    annotation: &Annotation,
    fim: Option<&FileImportMap<'db>>,
    marker: TypeId<'db>,
) -> Option<usize> {
    let name = if fim.is_some() {
        let tid = annotation_type(db, view, annotation, fim, marker)?;
        let fqn = tid.fqn_ref(db);
        if fqn.package != "kotlin" || fqn.class_path.len() != 1 {
            return None;
        }
        fqn.class_path[0].as_str()
    } else {
        let qualifier = annotation.qualifier.as_deref()?;
        if qualifier.len() != 1 || qualifier[0].as_str() != "kotlin" {
            return None;
        }
        annotation.name.as_str()
    };
    match name {
        "RequiresOptIn" => Some(1),
        "Experimental" => Some(0),
        _ => None,
    }
}

/// Read the marker's level, defaulting an omitted level to ERROR.
fn optin_level_is_error(
    db: &dyn Db,
    marker: &vlie_def::TypeDecl,
    annotation_index: usize,
    annotation: &Annotation,
    level_position: usize,
) -> bool {
    let level_index = annotation
        .arguments
        .iter()
        .position(|a| a.name.as_ref().is_some_and(|n| n.as_str() == "level"))
        .or_else(|| {
            annotation
                .arguments
                .get(level_position)
                .filter(|arg| arg.name.is_none())
                .map(|_| level_position)
        });
    let Some(level_index) = level_index else {
        return true;
    };
    if marker.source_location(db).is_some() {
        return resolved_source_level(db, marker, annotation_index, level_index)
            .is_some_and(|level| level.as_str() == "ERROR");
    }
    annotation.arguments[level_index]
        .enum_constant
        .as_ref()
        .is_some_and(|entry| entry.as_str() == "ERROR")
}

/// Resolve an enum-valued annotation constant using the annotation's own
/// lowered body. This also handles imported enum names and parentheses.
fn resolved_source_level(
    db: &dyn Db,
    marker: &vlie_def::TypeDecl,
    annotation_index: usize,
    level_index: usize,
) -> Option<SmolStr> {
    use vlie_common::SyntaxKind;
    let loc = marker.source_location(db)?;
    let sf = db.lookup_file(loc.file)?;
    let root = vlie_parser::queries::full_cst(db, sf).cst();
    let declaration = vlie_def::declaration_node(&root, loc.ast_id, sf.language(db))?;
    let annotations = vlie_def::decl_syntax::annotation_nodes(&declaration, sf.language(db));
    let annotation = annotations.get(annotation_index)?;
    let arg = annotation
        .children()
        .find(|node| node.kind() == SyntaxKind::KT_VALUE_ARG_LIST)?
        .children()
        .filter(|node| node.kind() == SyntaxKind::KT_VALUE_ARG)
        .nth(level_index)?;
    let mut value = arg.children().last()?;
    while value.kind() == SyntaxKind::KT_PAREN_EXPR {
        value = value.first_child()?;
    }
    let (func, _) = vlie_hir::annotation_sites(db, sf, &root)
        .into_iter()
        .find(|(_, node)| *node == declaration)?;
    let body = vlie_hir::function_body(db, func);
    let inference = vlie_infer::inference(db, func);
    for (id, ptr) in body.source_map.expr_map_back.iter() {
        let Some(ptr) = ptr else {
            continue;
        };
        if value.text_range() != ptr.range {
            continue;
        }
        let Some(def) = inference
            .field_resolutions
            .get(id)
            .or_else(|| inference.path_resolutions.get(id))
        else {
            continue;
        };
        let DefKind::Field(member) = def.kind else {
            continue;
        };
        let owner = member.owner.fqn(db);
        let level_enum = match owner.class_path.as_ref() {
            [outer, inner] => {
                inner == "Level" && matches!(outer.as_str(), "RequiresOptIn" | "Experimental")
            }
            [binary] => matches!(
                binary.as_str(),
                "RequiresOptIn$Level" | "Experimental$Level"
            ),
            _ => false,
        };
        if owner.package != "kotlin" || !level_enum {
            continue;
        }
        let decl = vlie_def::type_decl_from(db, loc.file, member.owner);
        let field = decl.member(db, member.index)?;
        if matches!(field.kind, vlie_def::MemberDeclKind::EnumConstant { .. }) {
            return Some(SmolStr::new(field.name.as_str()));
        }
    }
    None
}

/// The marker identities the use at `range` accepts: those of the file, and
/// those of each declaration, statement and expression around the use that
/// carries annotations.
fn allowed_markers<'db>(
    cx: &HirContext<'_, 'db>,
    view: ClassViewKey<'db>,
    range: rowan::TextRange,
) -> FxHashSet<TypeId<'db>> {
    let db = cx.db();
    let mut allowed = FxHashSet::default();
    let tree = item_tree(db, cx.file());
    let fim = vlie_resolve::file_import_map(db, cx.file());
    collect_markers(db, view, &fim, &[], &tree.file_annotations, &mut allowed);
    let root = vlie_parser::queries::full_cst(db, cx.file()).cst();
    let classes = enclosing_classes(cx, tree, &root);
    let innermost = match root.covering_element(range) {
        rowan::NodeOrToken::Node(node) => Some(node),
        rowan::NodeOrToken::Token(token) => token.parent(),
    };
    for node in innermost.into_iter().flat_map(|node| node.ancestors()) {
        let annotations = vlie_def::decl_syntax::kotlin_annotations_on(&node);
        if annotations.is_empty() {
            continue;
        }
        // A class's own annotations are written outside the class.
        let scope: Vec<SmolStr> = classes
            .iter()
            .take_while(|(class, _)| {
                *class != node && class.text_range().contains_range(node.text_range())
            })
            .map(|(_, name)| name.clone())
            .collect();
        collect_markers(db, view, &fim, &scope, &annotations, &mut allowed);
    }
    allowed
}

/// The classes around the body `cx` walks, outermost first, each with its
/// declaration in the file's tree `root` and its name.
fn enclosing_classes(
    cx: &HirContext<'_, '_>,
    tree: &vlie_def::ItemTree,
    root: &SyntaxNode,
) -> Vec<(SyntaxNode, SmolStr)> {
    let mut classes = Vec::new();
    let Some(loc) = cx.func().item_loc(cx.db()) else {
        return classes;
    };
    let mut next = match tree.items.get(loc.top_level as usize) {
        Some(Item::Class(class)) => Some(class),
        _ => None,
    };
    let mut nesting = loc.nesting.iter();
    while let Some(class) = next {
        let Some(node) = vlie_def::declaration_node(root, class.ast_id, cx.language()) else {
            break;
        };
        let name = class
            .name
            .as_ref()
            .map_or("Companion", |name| name.as_str());
        classes.push((node, SmolStr::new(name)));
        next = nesting
            .next()
            .and_then(|&index| match class.members.get(index as usize) {
                Some(MemberItem::Nested(inner)) => Some(inner),
                _ => None,
            });
    }
    classes
}

/// Resolve propagated annotations and opt-in class literals in the caller's
/// own scope. The marker identity is independent of import aliases.
fn collect_markers<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    fim: &FileImportMap<'db>,
    scope: &[SmolStr],
    annotations: &[Annotation],
    out: &mut FxHashSet<TypeId<'db>>,
) {
    let resolve = |qualifier, name| {
        let ty = TypeRef::Named {
            qualifier,
            name,
            type_args: Box::new([]),
            qualifier_args: Box::default(),
            nullable: vlie_types::Nullability::NotNull,
        };
        vlie_resolve::resolve_type_ref_to_id_in_class_scope(db, fim, &ty, scope)
            .map(|tid| vlie_def::canonical_in_view(db, view, tid))
    };
    for ann in annotations {
        let Some(tid) = resolve(ann.qualifier.clone().unwrap_or_default(), ann.name.clone()) else {
            continue;
        };
        out.insert(tid);
        let fqn = tid.fqn(db);
        if fqn.package != "kotlin"
            || !fqn
                .class_path
                .last()
                .is_some_and(|name| matches!(name.as_str(), "OptIn" | "UseExperimental"))
        {
            continue;
        }
        let mut pending: Vec<_> = ann.arguments.iter().collect();
        while let Some(arg) = pending.pop() {
            if let Some(elements) = &arg.elements {
                pending.extend(elements.iter());
            }
            if let Some((name, qualifier)) = arg
                .class_literal
                .as_deref()
                .and_then(|segments| segments.split_last())
                && let Some(marker) = resolve(qualifier.to_vec().into_boxed_slice(), name.clone())
            {
                out.insert(marker);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrelated_enum_entry_does_not_establish_an_error_level() {
        let (mut db, _) = vlie_salsa::TestDb::single_kotlin(
            "enum class Other { ERROR }\n@RequiresOptIn(level = Other.ERROR) annotation class Marker",
        );
        db.seal_workspace();
        let db = db.db();
        let marker = vlie_def::resolve_type_id(db, "", "Marker").expect("source marker");
        let decl = vlie_def::type_decl(db, marker);
        let annotations = decl.annotations(db);
        assert_eq!(
            annotations[0].arguments[0]
                .enum_constant
                .as_ref()
                .map(|name| name.as_str()),
            Some("ERROR")
        );
        assert!(!optin_level_is_error(db, &decl, 0, &annotations[0], 1));
    }

    /// kotlinc's `-opt-in=<marker>` opts the whole compilation in, and only to
    /// the markers it names.
    #[test]
    fn a_compiler_opt_in_option_accepts_only_the_markers_it_names() {
        use std::collections::BTreeMap;
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions, TestDb};

        let mut db = TestDb::new();
        db.add_file_at(
            "RequiresOptIn.kt",
            "package kotlin\nannotation class RequiresOptIn(val message: String = \"\")",
            vlie_common::Language::Kotlin,
        );
        let (file, file_id) = db.add_file_at(
            "Use.kt",
            "package api\n\
             @RequiresOptIn annotation class Internal\n\
             @RequiresOptIn annotation class Experimental\n\
             @Internal fun internal() {}\n\
             @Experimental fun experimental() {}\n\
             fun caller() { internal(); experimental() }",
            vlie_common::Language::Kotlin,
        );
        db.seal_workspace();
        let id = CompilationId {
            module: ":m".into(),
            name: "main".into(),
        };
        for (args, expected) in [
            (&[][..], &["internal", "experimental"][..]),
            (&["-opt-in=api.Internal"], &["experimental"]),
            (&["-opt-in", "api.Internal"], &["experimental"]),
            (&["-opt-in=api.Internal,api.Experimental"], &[]),
        ] {
            let args: Vec<String> = args.iter().map(ToString::to_string).collect();
            let compilation = Compilation {
                kotlinc: Some(std::sync::Arc::new(KotlincOptions::parse(&args))),
                ..Compilation::default()
            };
            let input = FileCompilations::new(
                db.db(),
                BTreeMap::from([(file_id, id.clone())]),
                BTreeMap::from([(id.clone(), compilation)]),
            );
            db.db_mut().set_file_compilations(input);
            let reported: Vec<String> = crate::all_diagnostics(db.db(), file)
                .iter()
                .filter(|d| d.kind == DiagnosticKind::KOptInUsageError)
                .map(|d| {
                    d.message()
                        .split('\'')
                        .nth(1)
                        .unwrap_or_default()
                        .to_owned()
                })
                .collect();
            assert_eq!(reported, expected, "options: {args:?}");
        }
    }
}
