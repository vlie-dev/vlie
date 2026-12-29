// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K15001 — enforce error-level opt-in markers on resolved Kotlin uses.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_def::{Annotation, ClassViewKey, DeclKind, Item, MemberItem, TypeRef, queries::item_tree};
use vlie_hir::{DefKind, Expr, FunctionLoc, HirNode};
use vlie_resolve::{FileImportMap, resolve_type_ref_to_id};
use vlie_salsa::{Db, DeclOrigin, TypeId};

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
        let class_annotations = decl.annotations(db);
        let annotations = own.as_ref().map_or(&[][..], |m| m.annotations.as_ref());
        let mut markers = error_markers(db, view, annotations, declaring_fim.as_deref(), owner);
        markers.extend(error_markers(
            db,
            view,
            &class_annotations,
            declaring_fim.as_deref(),
            owner,
        ));
        if markers.is_empty() {
            return;
        }
        let tree = item_tree(db, cx.file());
        let allowed = allowed_markers(db, view, tree, cx.func());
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

/// The marker identities accepted by the file and enclosing declarations.
fn allowed_markers<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tree: &vlie_def::ItemTree,
    func: FunctionLoc<'db>,
) -> FxHashSet<TypeId<'db>> {
    let mut allowed = FxHashSet::default();
    let Some(file) = db.lookup_file(func.file(db)) else {
        return allowed;
    };
    let fim = vlie_resolve::file_import_map(db, file);
    let mut scope = Vec::new();
    collect_markers(db, view, &fim, &scope, &tree.file_annotations, &mut allowed);
    let Some(loc) = func.item_loc(db) else {
        return allowed;
    };
    match tree.items.get(loc.top_level as usize) {
        Some(Item::Class(top)) => {
            let mut cls = top;
            collect_markers(db, view, &fim, &scope, &cls.annotations, &mut allowed);
            scope.push(SmolStr::new(
                cls.name.as_ref().map_or("Companion", |name| name.as_str()),
            ));
            for &idx in loc.nesting.iter() {
                let Some(MemberItem::Nested(inner)) = cls.members.get(idx as usize) else {
                    break;
                };
                cls = inner;
                collect_markers(db, view, &fim, &scope, &cls.annotations, &mut allowed);
                scope.push(SmolStr::new(
                    cls.name.as_ref().map_or("Companion", |name| name.as_str()),
                ));
            }
            let annotations: &[Annotation] = match func.class_member(db, tree) {
                Some(MemberItem::Method(m)) => &m.annotations,
                Some(MemberItem::Constructor(c)) => &c.annotations,
                Some(MemberItem::Property(p)) => &p.annotations,
                _ => &[],
            };
            collect_markers(db, view, &fim, &scope, annotations, &mut allowed);
        }
        Some(Item::Function(f)) => {
            collect_markers(db, view, &fim, &scope, &f.annotations, &mut allowed);
        }
        Some(Item::Property(p)) => {
            collect_markers(db, view, &fim, &scope, &p.annotations, &mut allowed);
        }
        _ => {}
    }
    allowed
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
                .map(|d| d.message().split('\'').nth(1).unwrap_or_default().to_owned())
                .collect();
            assert_eq!(reported, expected, "options: {args:?}");
        }
    }
}
