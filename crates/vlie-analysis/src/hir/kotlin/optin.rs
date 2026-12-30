// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K15001 — enforce error-level opt-in markers on resolved Kotlin uses.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::decl_syntax::kotlin_node_annotations;
use vlie_def::{Annotation, ClassViewKey, DeclKind, Item, MemberItem, TypeRef, queries::item_tree};
use vlie_hir::{BindingId, DefKind, Expr, ExprId, HirNode, MemberId, Pat, PatId, Stmt};
use vlie_parser::AstNode;
use vlie_parser::ast::kotlin::KtName;
use vlie_resolve::{FileImportMap, resolve_type_ref_to_id};
use vlie_salsa::{Db, DeclOrigin, FileId, KotlincOptions, SourceFile, TypeId, kotlinc_options_of};
use vlie_types::TypeKind;

use crate::hir::{HirCheck, HirContext, HirVisitor};

/// K15001 — a resolved use requires an error-level opt-in marker.
pub struct KotlinOptInUsageCheck;

impl HirCheck for KotlinOptInUsageCheck {
    fn name(&self) -> &'static str {
        "KotlinOptInUsageCheck"
    }
    fn codes(&self) -> &'static [DiagnosticKind] {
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
        // Per kotlinc's `FirOptInUsageBaseChecker`, constructors and type
        // references check the target class's own markers, while member
        // accesses check the use-site dispatch receiver type rather than the
        // declaring superclass (so an internal base class implementing a
        // public interface does not leak its marker onto public subclasses).
        let class_marker_owner = class_marker_owner(cx, use_id, target.kind, owner, own.as_ref());
        if let Some(class) = class_marker_owner {
            markers.extend(class_markers(db, view, class));
        }
        if markers.is_empty() {
            return;
        }
        let options = kotlinc_options_of(db, cx.file().file_id(db));
        markers.retain(|&marker| !module_accepts(db, options.as_deref(), marker));
        if markers.is_empty() {
            return;
        }
        let allowed = allowed_markers(db, view, cx.file(), range);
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
            if !allowed.contains(&marker) && reported.insert(marker) {
                let fqn = marker.fqn(db);
                let marker_name = fqn
                    .class_path
                    .last()
                    .map(|name| SmolStr::new(name.as_str()))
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

/// The class whose own markers a use of `member`, declared by `owner`,
/// requires.
///
/// A constructor, a type reference and a static member require those of
/// `owner`. An instance member requires those of the class it is called on,
/// which can opt in to what the declaring class requires. A value of no class
/// type, as of a type parameter, and one whose type is declared as an alias
/// require nothing. An implicit receiver is of its class whatever its
/// declaration writes.
fn class_marker_owner<'db>(
    cx: &HirContext<'_, 'db>,
    use_id: ExprId<'db>,
    kind: DefKind<'db>,
    owner: TypeId<'db>,
    member: Option<&vlie_def::MemberDecl>,
) -> Option<TypeId<'db>> {
    let db = cx.db();
    let view = ClassViewKey::of_file(db, cx.file().file_id(db));
    if matches!(kind, DefKind::Constructor(_) | DefKind::Type(_))
        || member.is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC))
    {
        return Some(owner);
    }
    if vlie_def::type_decl_in(db, view, owner).is_kotlin_file_facade(db) {
        return None;
    }
    let written = match cx.expr(use_id) {
        Expr::Call { receiver, .. } => *receiver,
        Expr::FieldAccess { receiver, .. } => Some(*receiver),
        _ => None,
    };
    if written.is_some_and(|receiver| is_declared_as_alias(cx, receiver)) {
        return None;
    }
    let class_of = |ty: vlie_types::Type<'db>| match ty.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    };
    if let Some(dispatch) = cx.inference().dispatch_receiver_type(use_id) {
        return class_of(dispatch);
    }
    // A name that no receiver is recorded for belongs to the nearest implicit
    // receiver that has the member.
    let implicit = written.is_none().then(|| {
        let mut classes = cx
            .implicit_receivers(use_id)
            .into_iter()
            .filter_map(class_of);
        classes.find(|&class| {
            class == owner
                || crate::reference_types::all_supertypes(db, view, class).contains(&owner)
        })
    });
    Some(implicit.flatten().unwrap_or(owner))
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
    match vlie_def::class_item_for_fqn(tree, member.owner.fqn_ref(db)) {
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
            .declaration(db, tree)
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

/// Whether the marker's level is ERROR, as an omitted level is. kotlinc reads
/// the level by the name of the enum entry alone, whichever enum declares it,
/// and an entry not named `WARNING` is an error level.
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
            .is_some_and(|level| level.as_str() != "WARNING");
    }
    annotation.arguments[level_index]
        .enum_constant
        .as_ref()
        .is_some_and(|entry| entry.as_str() != "WARNING")
}

/// Resolve an enum-valued annotation constant using the annotation's own
/// lowered body. This also handles imported enum names and parentheses.
fn resolved_source_level(
    db: &dyn Db,
    marker: &vlie_def::TypeDecl,
    annotation_index: usize,
    level_index: usize,
) -> Option<SmolStr> {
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
    let body_base = vlie_hir::body_base_offset(db, func);
    let inference = vlie_infer::inference(db, func);
    for (id, ptr) in body.source_map.expr_source_entries() {
        let Some(ptr) = ptr else {
            continue;
        };
        if value.text_range() != ptr.file_range(body_base) {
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
        let decl = vlie_def::type_decl_from(db, loc.file, member.owner);
        let field = decl.member(db, member.index)?;
        if matches!(field.kind, vlie_def::MemberDeclKind::EnumConstant { .. }) {
            return Some(SmolStr::new(field.name.as_str()));
        }
    }
    None
}

/// Whether an `-opt-in` option of the file's module names `marker`, by its
/// qualified name with a `.` before each class of its path. A `$` is a part of
/// the name of the class that holds it, as in kotlinc's `ClassId`.
fn module_accepts(db: &dyn Db, options: Option<&KotlincOptions>, marker: TypeId<'_>) -> bool {
    let Some(options) = options.filter(|options| !options.opt_in.is_empty()) else {
        return false;
    };
    let fqn = marker.fqn(db);
    let segments = (fqn.package.split('.').filter(|package| !package.is_empty()))
        .chain(fqn.class_path.iter().map(SmolStr::as_str));
    options
        .opt_in
        .iter()
        .any(|accepted| accepted.split('.').eq(segments.clone()))
}

/// The marker identities accepted at `range` of `file`: those that the file's
/// annotations and the annotations of each declaration or expression around
/// `range` name, as kotlinc's `annotationContainers` holds them. An
/// annotation on a property counts for the parts its use-site target names.
fn allowed_markers<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    file: SourceFile,
    range: TextRange,
) -> FxHashSet<TypeId<'db>> {
    let mut allowed = FxHashSet::default();
    let fim = vlie_resolve::file_import_map(db, file);
    let mut scope = Vec::new();
    let tree = item_tree(db, file);
    collect_markers(db, view, &fim, &scope, &tree.file_annotations, &mut allowed);
    let root = vlie_parser::queries::full_cst(db, file).cst();
    if !root.text_range().contains_range(range) {
        return allowed;
    }
    let element = root.covering_element(range);
    let mut around: Vec<_> = element.ancestors().collect();
    around.reverse();
    for (index, node) in around.iter().enumerate() {
        let accessor = match node.kind() {
            SyntaxKind::KT_PROPERTY_DECL => around.get(index + 1).map(|part| part.kind()),
            _ => None,
        };
        let mut annotations = kotlin_node_annotations(node).into_vec();
        annotations.retain(|annotation| applies_to_container(node.kind(), annotation, accessor));
        // The primary constructor calls the superclass's.
        if (around.get(index + 1)).is_some_and(|n| n.kind() == SyntaxKind::KT_SUPER_TYPE_LIST) {
            annotations.extend(
                node.children()
                    .filter(|child| child.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
                    .flat_map(|constructor| kotlin_node_annotations(&constructor)),
            );
        }
        collect_markers(db, view, &fim, &scope, &annotations, &mut allowed);
        if matches!(
            node.kind(),
            SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
        ) {
            scope.push(
                (node.children())
                    .find_map(KtName::cast)
                    .and_then(|name| name.ident_token())
                    .map_or_else(
                        || SmolStr::new_static("Companion"),
                        |name| SmolStr::new(vlie_parser::identifier_name(name.text())),
                    ),
            );
        }
    }
    allowed
}

/// Whether `annotation`, written on a container of kind `kind`, counts at a
/// use inside the container. The use is in the `accessor` of a property, if
/// any.
fn applies_to_container(
    kind: SyntaxKind,
    annotation: &Annotation,
    accessor: Option<SyntaxKind>,
) -> bool {
    let target = annotation.use_site.as_ref().map(|name| name.as_str());
    match kind {
        SyntaxKind::KT_PROPERTY_DECL => match target {
            None | Some("property") => true,
            Some("get") => accessor == Some(SyntaxKind::KT_GETTER),
            Some("set" | "setparam") => accessor == Some(SyntaxKind::KT_SETTER),
            _ => false,
        },
        SyntaxKind::KT_CLASS_PARAM => matches!(target, None | Some("param" | "property")),
        _ => target.is_none(),
    }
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
    fn unresolved_enum_entry_does_not_establish_an_error_level() {
        let (mut db, _) = vlie_salsa::TestDb::single_kotlin(
            "enum class Other { WARNING }\n@RequiresOptIn(level = Other.ERROR) annotation class Marker",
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

    #[test]
    fn compilation_opt_in_controls_k15001_and_invalidates_on_change() {
        use salsa::Setter;
        use std::collections::BTreeMap;
        use std::sync::Arc;
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

        let source_a = "\
package p
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Exp
@Exp
fun callExp(): Int = 1
fun useA(): Int = callExp()
";
        let source_b = "\
package p
fun useB(): Int = callExp()
";
        let mut db = vlie_salsa::TestDb::new();
        db.add_kotlin(
            "package kotlin\nannotation class RequiresOptIn(val message: String = \"\", val level: Level = Level.ERROR) { enum class Level { WARNING, ERROR } }\n",
        );
        let (file_a, file_id_a) = db.add_kotlin(source_a);
        let (file_b, file_id_b) = db.add_kotlin(source_b);
        db.seal_workspace();
        let comp_a = CompilationId {
            module: SmolStr::new_static("app"),
            name: SmolStr::new_static("main"),
        };
        let comp_b = CompilationId {
            module: SmolStr::new_static("other"),
            name: SmolStr::new_static("main"),
        };
        let make_comps = |args_a: &[String], args_b: &[String]| {
            BTreeMap::from([
                (
                    comp_a.clone(),
                    Compilation {
                        kotlinc: Some(Arc::new(KotlincOptions::parse(args_a))),
                        ..Compilation::default()
                    },
                ),
                (
                    comp_b.clone(),
                    Compilation {
                        kotlinc: Some(Arc::new(KotlincOptions::parse(args_b))),
                        ..Compilation::default()
                    },
                ),
            ])
        };
        let table = FileCompilations::new(
            db.db(),
            BTreeMap::from([(file_id_a, comp_a.clone()), (file_id_b, comp_b.clone())]),
            make_comps(&[], &[]),
        );
        db.db_mut().set_file_compilations(table);

        let count_k15001 = |db: &dyn Db, f: SourceFile| {
            crate::all_diagnostics(db, f)
                .iter()
                .filter(|d| d.kind == DiagnosticKind::KOptInUsageError)
                .count()
        };
        assert_eq!(count_k15001(db.db(), file_a), 1);
        assert_eq!(count_k15001(db.db(), file_b), 1);

        // Opting in comp_a via `-opt-in=` silences file_a while leaving comp_b isolated.
        table
            .set_compilations(db.db_mut())
            .to(make_comps(&["-opt-in=p.Exp".to_string()], &[]));
        assert_eq!(count_k15001(db.db(), file_a), 0);
        assert_eq!(count_k15001(db.db(), file_b), 1);

        // `-Xopt-in=` also suppresses comp_b while changing comp_a to an unrelated marker invalidates file_a.
        table.set_compilations(db.db_mut()).to(make_comps(
            &["-opt-in=p.Other".to_string()],
            &["-Xopt-in=p.Exp".to_string()],
        ));
        assert_eq!(count_k15001(db.db(), file_a), 1);
        assert_eq!(count_k15001(db.db(), file_b), 0);
    }

    /// A file that uses an API of each of four markers, in a module with no
    /// options yet.
    struct OptInModule {
        db: vlie_salsa::TestDb,
        file: SourceFile,
        files: Vec<vlie_salsa::FileId>,
    }

    impl OptInModule {
        fn new() -> Self {
            let mut db = vlie_salsa::TestDb::new();
            let (_, library) = db.add_kotlin("package kotlin\nannotation class RequiresOptIn");
            let (file, file_id) = db.add_kotlin(
                "package api\n\
                 @RequiresOptIn annotation class Internal\n\
                 @RequiresOptIn annotation class Preview\n\
                 @Internal fun internalApi() {}\n\
                 @Preview fun previewApi() {}\n\
                 class Api { @RequiresOptIn annotation class Nested }\n\
                 @Api.Nested fun nestedApi() {}\n\
                 @RequiresOptIn annotation class `Api$Dollar`\n\
                 @`Api$Dollar` fun dollarApi() {}\n\
                 fun caller() { internalApi(); previewApi(); nestedApi(); dollarApi() }",
            );
            db.seal_workspace();
            let mut module = Self {
                db,
                file,
                files: vec![library, file_id],
            };
            module.set_opt_in(&[]);
            module
        }

        /// Give the module `opt_in` as kotlinc's `-opt-in` options.
        fn set_opt_in(&mut self, opt_in: &[&str]) {
            use vlie_salsa::{Compilation, CompilationId, FileCompilations};
            let id = CompilationId {
                module: "m".into(),
                name: "main".into(),
            };
            let args: Vec<String> = opt_in.iter().map(|m| format!("-opt-in={m}")).collect();
            let compilation = Compilation {
                kotlinc: Some(std::sync::Arc::new(KotlincOptions::parse(&args))),
                ..Compilation::default()
            };
            let input = FileCompilations::new(
                self.db.db(),
                self.files.iter().map(|&file| (file, id.clone())).collect(),
                std::collections::BTreeMap::from([(id, compilation)]),
            );
            self.db.db_mut().set_file_compilations(input);
        }

        /// The names K15001 reports, and those of their markers.
        fn reported(&self) -> Vec<(String, String)> {
            crate::all_diagnostics(self.db.db(), self.file)
                .iter()
                .filter(|d| d.kind == DiagnosticKind::KOptInUsageError)
                .map(|d| (d.args[0].to_string(), d.args[1].to_string()))
                .collect()
        }
    }

    fn uses(names: &[(&str, &str)]) -> Vec<(String, String)> {
        let owned = |&(name, marker): &(&str, &str)| (name.to_owned(), marker.to_owned());
        names.iter().map(owned).collect()
    }

    /// kotlinc accepts a use of every marker the module's `-opt-in` options
    /// name, and still reports the markers they don't.
    #[test]
    fn module_opt_in_option_accepts_only_the_markers_it_names() {
        let mut module = OptInModule::new();
        module.set_opt_in(&["api.Internal", "api.Api.Nested", "api.Api$Dollar"]);
        assert_eq!(module.reported(), uses(&[("previewApi", "Preview")]));
    }

    /// A `$` belongs to a class's name: it is no nesting separator.
    #[test]
    fn module_opt_in_option_tells_a_dollar_from_a_nested_class() {
        let mut module = OptInModule::new();
        module.set_opt_in(&[
            "api.Internal",
            "api.Preview",
            "api.Api$Nested",
            "api.Api.Dollar",
        ]);
        assert_eq!(
            module.reported(),
            uses(&[("nestedApi", "Nested"), ("dollarApi", "Api$Dollar")])
        );
    }

    /// The reports follow an edit of the module's options in one database,
    /// and an edit leaves the reports of every other marker as they were.
    #[test]
    fn module_opt_in_option_edit_updates_the_reports() {
        let internal = ("internalApi", "Internal");
        let others = [
            ("previewApi", "Preview"),
            ("nestedApi", "Nested"),
            ("dollarApi", "Api$Dollar"),
        ];
        let every: Vec<_> = std::iter::once(internal).chain(others).collect();
        let mut module = OptInModule::new();
        assert_eq!(module.reported(), uses(&every));
        module.set_opt_in(&["api.Internal"]);
        assert_eq!(module.reported(), uses(&others));
        module.set_opt_in(&["api.Preview"]);
        assert_eq!(module.reported(), uses(&[internal, others[1], others[2]]));
        module.set_opt_in(&[]);
        assert_eq!(module.reported(), uses(&every));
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
