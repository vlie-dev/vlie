// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K15001 — enforce error-level opt-in markers on resolved Kotlin uses.

mod aliases;

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{DefKind, Expr, ExprId, HirNode};
use vlie_item_tree::decl_syntax::kotlin_node_annotations;
use vlie_item_tree::{Annotation, TypeRef, queries::item_tree};
use vlie_name_resolution::{FileImportMap, resolve_type_ref_to_id};
use vlie_parse_queries::AstNode;
use vlie_parse_queries::ast::kotlin::KtName;
use vlie_salsa::{Db, DeclOrigin, KotlincOptions, SourceFile, TypeId, kotlinc_options_of};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::TypeKind;

use vlie_analysis_hir_context::{HirCheck, HirContext, HirVisitor, OptInFacts};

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
            _ => return,
        };
        // A name that resolves to no declaration but calls a method is a
        // synthetic property of Java accessors.
        let synthetic = target.is_none();
        let Some(target) = target.or_else(|| cx.call_resolution(use_id)) else {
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
        let Some(range) = cx.expr_range(id) else {
            return;
        };
        let mut facts = cx.opt_in_facts().borrow_mut();
        let decl = vlie_declaration_index::type_decl_in(db, view, owner);
        let declaring_fim = match owner.origin(db) {
            DeclOrigin::Source(file) => db
                .lookup_file(file)
                .map(|sf| vlie_name_resolution::file_import_map(db, sf)),
            _ => None,
        };
        let own = index.and_then(|index| decl.member(db, index));
        // A synthetic property has none of the annotations of its accessors.
        let annotations = own
            .as_ref()
            .filter(|_| !synthetic)
            .map_or(&[][..], |m| m.annotations.as_ref());
        let mut markers = error_markers(db, view, annotations, declaring_fim.as_deref(), owner);
        // Per kotlinc's `FirOptInUsageBaseChecker`, constructors and type
        // references check the target class's own markers, while member
        // accesses check the use-site dispatch receiver type rather than the
        // declaring superclass (so an internal base class implementing a
        // public interface does not leak its marker onto public subclasses).
        let class_marker_owner = class_marker_owner(cx, use_id, target.kind, owner, own.as_ref());
        if let Some((class, written)) = class_marker_owner {
            let facts = &mut *facts;
            let class_markers = facts
                .classes
                .entry(class)
                .or_insert_with(|| class_markers(db, view, class));
            if !class_markers.is_empty()
                && !written
                    .is_some_and(|id| aliases::is_declared_as_alias(cx, &mut facts.receivers, id))
            {
                markers.extend_from_slice(class_markers);
            }
        }
        if markers.is_empty() {
            return;
        }
        let options = kotlinc_options_of(db, cx.file().file_id(db));
        markers.retain(|&marker| !module_accepts(db, options.as_deref(), marker));
        if markers.is_empty() {
            return;
        }
        remove_allowed(db, view, cx.file(), range, &mut facts, &mut markers);
        if markers.is_empty() {
            return;
        }
        let mut reported = FxHashSet::default();
        // A constructor is named as its class is, and a synthetic property as
        // the use writes it.
        let name = match cx.expr(use_id) {
            Expr::FieldAccess { name, .. } if synthetic => name.clone(),
            Expr::Path(path) if synthetic => path.segments.last().cloned().unwrap_or_default(),
            _ => own
                .filter(|_| !matches!(target.kind, DefKind::Constructor(_)))
                .map_or_else(
                    || simple_name(db, owner),
                    |member| SmolStr::new(member.name.as_str()),
                ),
        };
        for marker in markers {
            if reported.insert(marker) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KOptInUsageError,
                    range,
                    [name.clone(), simple_name(db, marker)],
                ));
            }
        }
    }

    fn finish(&mut self, _cx: &HirContext<'_, '_>, _out: &mut Vec<Diagnostic>) {
        vlie_runtime::counters::record_check(DiagnosticKind::KOptInUsageError);
    }
}

/// The last name of the path of `class`.
fn simple_name(db: &dyn Db, class: TypeId<'_>) -> SmolStr {
    let path = &class.fqn_ref(db).class_path;
    path.last()
        .map(|name| SmolStr::new(name.as_str()))
        .unwrap_or_default()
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
    member: Option<&vlie_declaration_types::MemberDecl>,
) -> Option<(TypeId<'db>, Option<ExprId<'db>>)> {
    let db = cx.db();
    let view = ClassViewKey::of_file(db, cx.file().file_id(db));
    if matches!(kind, DefKind::Constructor(_) | DefKind::Type(_))
        || member.is_some_and(|m| m.modifiers.contains(vlie_item_tree::Modifiers::STATIC))
    {
        return Some((owner, None));
    }
    if vlie_declaration_index::type_decl_in(db, view, owner).is_kotlin_file_facade(db) {
        return None;
    }
    let written = match cx.expr(use_id) {
        Expr::Call { receiver, .. } => *receiver,
        Expr::FieldAccess { receiver, .. } => Some(*receiver),
        _ => None,
    };
    let class_of = |ty: vlie_type_model::Type<'db>| match ty.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    };
    if let Some(dispatch) = cx.inference().dispatch_receiver_type(use_id) {
        return Some((class_of(dispatch)?, written));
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
    Some((implicit.flatten().unwrap_or(owner), written))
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
            .map(|sf| vlie_name_resolution::file_import_map(db, sf)),
        _ => None,
    };
    let annotations = vlie_declaration_index::type_decl_in(db, view, class).annotations(db);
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
            nullable: vlie_type_model::Nullability::NotNull,
        };
        if vlie_declaration_index::type_decl_in(db, view, owner).is_kotlin_file_facade(db) {
            return resolve_type_ref_to_id(db, fim, &type_ref)
                .map(|marker| vlie_declaration_index::canonical_in_view(db, view, marker));
        }
        return vlie_name_resolution::resolve_type_ref_in_class_in(db, view, owner, &type_ref);
    }
    let package = ann
        .qualifier
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|n| n.as_str())
        .collect::<Vec<_>>()
        .join(".");
    vlie_declaration_index::resolve_binary_class(db, view, &package, ann.name.as_str())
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
        if requires_opt_in(db, view, marker_tid) {
            markers.push(marker_tid);
        }
    }
    markers
}

/// Whether a use of what `marker_tid` marks requires an opt-in: it is an
/// experimental marker, and its level is known to be an error level.
///
/// Every file of a compilation that uses a marked declaration asks this, and
/// the answer reads the whole file of the marker. An edit there that keeps the
/// level backdates, so it checks none of those files again.
#[salsa::tracked(returns(copy))]
fn requires_opt_in<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, marker_tid: TypeId<'db>) -> bool {
    let marker_decl = vlie_declaration_index::type_decl_in(db, view, marker_tid);
    if marker_decl.kind(db) != DeclKind::AnnotationDecl {
        return false;
    }
    let marker_fim = match marker_tid.origin(db) {
        DeclOrigin::Source(file) => db
            .lookup_file(file)
            .map(|sf| vlie_name_resolution::file_import_map(db, sf)),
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
        return false;
    };
    optin_level_is_error(
        db,
        &marker_decl,
        annotation_index,
        requires_optin,
        level_position,
    )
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
    marker: &vlie_declaration_index::TypeDecl,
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
    let kotlin_source = marker.source_location(db).is_some_and(|location| {
        db.lookup_file(location.file)
            .is_some_and(|file| file.language(db).is_kotlin())
    });
    if kotlin_source {
        return resolved_source_level(db, marker, annotation_index, level_index)
            .is_some_and(|level| level.as_str() != "WARNING");
    }
    annotation.arguments[level_index]
        .enum_entry_name()
        .is_some_and(|entry| entry.as_str() != "WARNING")
}

/// Resolve an enum-valued annotation constant using the annotation's own
/// lowered body. This also handles imported enum names and parentheses.
fn resolved_source_level(
    db: &dyn Db,
    marker: &vlie_declaration_index::TypeDecl,
    annotation_index: usize,
    level_index: usize,
) -> Option<SmolStr> {
    let loc = marker.source_location(db)?;
    let sf = db.lookup_file(loc.file)?;
    let root = vlie_parse_queries::queries::full_cst(db, sf).cst();
    let declaration = vlie_item_tree::declaration_node(&root, loc.ast_id, sf.language(db))?;
    let annotations = vlie_item_tree::decl_syntax::annotation_nodes(&declaration, sf.language(db));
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
    let (func, _) = vlie_hir_queries::annotation_sites(db, sf, &root)
        .into_iter()
        .find(|(_, node)| *node == declaration)?;
    let body = vlie_hir_queries::function_body(db, func);
    let body_base = vlie_hir_queries::body_base_offset(db, func);
    let inference = vlie_inference_bodies::inference(db, func);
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
        let decl = vlie_declaration_index::type_decl_from(db, loc.file, member.owner);
        let field = decl.member(db, member.index)?;
        if matches!(
            field.kind,
            vlie_declaration_types::MemberDeclKind::EnumConstant
        ) {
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
    let fqn = marker.fqn_ref(db);
    let segments = (fqn.package.split('.').filter(|package| !package.is_empty()))
        .chain(fqn.class_path.iter().map(SmolStr::as_str));
    options
        .opt_in
        .iter()
        .any(|accepted| accepted.split('.').eq(segments.clone()))
}

/// Remove markers accepted by the file or a surrounding declaration or
/// expression. A property annotation applies only in its targeted parts.
fn remove_allowed<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    file: SourceFile,
    range: TextRange,
    facts: &mut OptInFacts<'db>,
    required: &mut Vec<TypeId<'db>>,
) {
    let fim = vlie_name_resolution::file_import_map(db, file);
    let mut scope = Vec::new();
    let file_markers = facts.file_markers.get_or_insert_with(|| {
        let mut markers = FxHashSet::default();
        let tree = item_tree(db, file);
        collect_markers(db, view, &fim, &scope, &tree.file_annotations, &mut markers);
        markers
    });
    required.retain(|id| !file_markers.contains(id));
    if required.is_empty() {
        return;
    }
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    if !root.text_range().contains_range(range) {
        return;
    }
    let element = root.covering_element(range);
    let mut around: Vec<_> = element.ancestors().collect();
    around.reverse();
    for (index, node) in around.iter().enumerate() {
        let accessor = match node.kind() {
            SyntaxKind::KT_PROPERTY_DECL => around.get(index + 1).map(|part| part.kind()),
            _ => None,
        };
        let primary = around
            .get(index + 1)
            .is_some_and(|n| n.kind() == SyntaxKind::KT_SUPER_TYPE_LIST);
        let part = if primary {
            Some(SyntaxKind::KT_SUPER_TYPE_LIST)
        } else {
            accessor
        };
        let local = facts
            .containers
            .entry((node.text_range(), node.kind(), part))
            .or_insert_with(|| {
                let mut annotations = kotlin_node_annotations(node).into_vec();
                annotations
                    .retain(|annotation| applies_to_container(node.kind(), annotation, accessor));
                // The primary constructor calls the superclass's.
                if primary {
                    annotations.extend(
                        node.children()
                            .filter(|child| child.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
                            .flat_map(|constructor| kotlin_node_annotations(&constructor)),
                    );
                }
                let mut local = FxHashSet::default();
                collect_markers(db, view, &fim, &scope, &annotations, &mut local);
                local
            });
        required.retain(|id| !local.contains(id));
        if required.is_empty() {
            return;
        }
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
                        |name| SmolStr::new(vlie_parse_queries::identifier_name(name.text())),
                    ),
            );
        }
    }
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
            nullable: vlie_type_model::Nullability::NotNull,
        };
        vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(db, fim, &ty, scope)
            .map(|tid| vlie_declaration_index::canonical_in_view(db, view, tid))
    };
    for ann in annotations {
        let Some(tid) = resolve(ann.qualifier.clone().unwrap_or_default(), ann.name.clone()) else {
            continue;
        };
        out.insert(tid);
        let fqn = tid.fqn_ref(db);
        let accepts = fqn.package == "kotlin"
            && fqn.class_path.len() == 1
            && matches!(fqn.class_path[0].as_str(), "OptIn" | "UseExperimental");
        if !accepts {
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
