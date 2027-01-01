// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The use of a deprecated type by name in a type position (JLS 9.6.4.6): a
//! field, parameter or return type, a supertype, a type argument, a cast or
//! a creation. The same codes as the body uses type inference reports,
//! J30001 `ForRemovalApiUse` and J30002 `DeprecatedApiUse`.
//!
//! An import names no use, as javac has had it since Java 9. A use inside
//! the outermost class that declares the type is exempt, and an ordinary
//! deprecation is also exempt inside a declaration that is itself
//! deprecated.
//!
//! The same type uses, imports included, report J30005 `NotInProfile` for a
//! class outside the compilation's `-profile`.

use smol_str::SmolStr;
use vlie_binary_declarations::Deprecation;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::ast::java::modifier_annotations;
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_salsa::{DeclOrigin, WellKnownAnnotation};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

pub struct DeprecatedTypeUseCheck;

impl SemanticCheck for DeprecatedTypeUseCheck {
    fn name(&self) -> &'static str {
        "DeprecatedTypeUseCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ForRemovalApiUse,
            DiagnosticKind::DeprecatedApiUse,
            DiagnosticKind::InternalProprietaryApiUse,
            DiagnosticKind::PreviewApiDisabled,
            DiagnosticKind::PreviewApiReflectiveUse,
            DiagnosticKind::ClassFileUnreadable,
            DiagnosticKind::NotInProfile,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(DeprecatedTypeUseVisitor)
    }
}

struct DeprecatedTypeUseVisitor;

impl SemanticVisitor for DeprecatedTypeUseVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_TYPE, SyntaxKind::CLASS_LITERAL_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // A class literal in a body is typed by inference, which reports
        // its class; one in an annotation's value, `@Bean(typed =
        // Old.class)`, is attributed by `Annotate` only, which checks the
        // class it names as a type use (`Attr.checkId`).
        if node.kind() == SyntaxKind::CLASS_LITERAL_EXPR
            && !node.ancestors().any(|a| a.kind() == SyntaxKind::ANNOTATION)
        {
            return;
        }
        let removal = cx.check_enabled(DiagnosticKind::ForRemovalApiUse);
        let ordinary = cx.check_enabled(DiagnosticKind::DeprecatedApiUse);
        let proprietary = cx.check_enabled(DiagnosticKind::InternalProprietaryApiUse);
        let preview_disabled =
            !vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db())).java_preview;
        let reflective = cx.check_enabled(DiagnosticKind::PreviewApiReflectiveUse);
        let unreadable = cx.check_enabled(DiagnosticKind::ClassFileUnreadable);
        let profile = vlie_salsa::compact_profile_of(cx.db(), cx.file().file_id(cx.db()));
        if !removal
            && !ordinary
            && !proprietary
            && !preview_disabled
            && !reflective
            && !unreadable
            && profile.is_none()
        {
            return;
        }
        if unreadable {
            vlie_runtime::counters::record_check(DiagnosticKind::ClassFileUnreadable);
        }
        if proprietary {
            vlie_runtime::counters::record_check(DiagnosticKind::InternalProprietaryApiUse);
        }
        if reflective {
            vlie_runtime::counters::record_check(DiagnosticKind::PreviewApiReflectiveUse);
        }
        if node
            .ancestors()
            .any(|a| matches!(a.kind(), SyntaxKind::IMPORT_DECL | SyntaxKind::PACKAGE_DECL))
            || vlie_analysis_declarations_java::in_unread_permits_clause(node, cx)
        {
            return;
        }
        let flags = TypeUseChecks {
            removal,
            ordinary,
            proprietary,
            preview_disabled,
            reflective,
            unreadable,
            profile,
        };
        let selected = if node.kind() == SyntaxKind::CLASS_LITERAL_EXPR {
            literal_class(node, cx).into_iter().collect()
        } else {
            selected_classes(node, cx)
        };
        for (tid, name) in selected {
            check_type_use(node, cx, &flags, tid, name, out);
        }
    }
}

/// The class the class literal `node` names, with its last name, where javac
/// reports its use; `None` for a primitive, `void` or an array literal.
fn literal_class<'db>(
    node: &SyntaxNode,
    cx: &SemanticContext<'db>,
) -> Option<(vlie_salsa::TypeId<'db>, rowan::TextRange)> {
    let named = node.children().next()?;
    let type_ref = super::annotation_values::qualifier_type_ref(&named)?;
    let tid = cx.resolve_type_ref_at(node, &type_ref)?;
    Some((tid, last_name(&named)?))
}

/// The lints and the compact profile a type use is checked against.
struct TypeUseChecks {
    removal: bool,
    ordinary: bool,
    proprietary: bool,
    preview_disabled: bool,
    reflective: bool,
    unreadable: bool,
    profile: Option<vlie_salsa::Profile>,
}

/// Each class a class type selects, with where javac reports its use: the
/// type itself at its last name, and each class its qualifier written as
/// plain names selects, as `Attr.visitSelect` attributes each with
/// `checkId`, so `Old.Inner` uses `Old` too. A qualifier written with type
/// arguments, `Outer<String>.Inner`, is a class type of its own, visited on
/// its own, and a qualifier that names a package selects no class.
fn selected_classes<'db>(
    node: &SyntaxNode,
    cx: &SemanticContext<'db>,
) -> Vec<(vlie_salsa::TypeId<'db>, rowan::TextRange)> {
    let mut selected = Vec::new();
    let type_ref = vlie_item_tree::java_type_ref(node);
    let vlie_item_tree::TypeRef::Named {
        qualifier, name, ..
    } = type_ref.unannotated()
    else {
        return selected;
    };
    let path: Vec<vlie_item_tree::Name> = qualifier.iter().chain([name]).cloned().collect();
    let written: Vec<vlie_parse_queries::SyntaxToken> = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .filter_map(|n| {
            n.children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
        })
        .collect();
    let root = node.ancestors().last().unwrap_or_else(|| node.clone());
    if let Some(offset) = path.len().checked_sub(written.len()) {
        for (i, token) in written
            .iter()
            .enumerate()
            .take(written.len().saturating_sub(1))
        {
            let (last, prefix) = path[..offset + i + 1]
                .split_last()
                .expect("a prefix holds its own name");
            let prefix_ref = vlie_item_tree::TypeRef::named(prefix, last.clone());
            if let Some(tid) = cx.resolve_type_ref_at(node, &prefix_ref) {
                selected.push((
                    tid,
                    vlie_parse_queries::positioning::member_selection(&root, token.text_range()),
                ));
            }
        }
    }
    if let Some(at) = last_name(node)
        && let Some(tid) = cx.resolve_type_ref_at(node, &type_ref)
    {
        selected.push((tid, at));
    }
    selected
}

/// The checks javac's `Attr.checkId` runs on a class a type use selects.
fn check_type_use(
    node: &SyntaxNode,
    cx: &SemanticContext<'_>,
    flags: &TypeUseChecks,
    tid: vlie_salsa::TypeId<'_>,
    name: rowan::TextRange,
    out: &mut Vec<Diagnostic>,
) {
    let TypeUseChecks {
        removal,
        ordinary,
        proprietary,
        preview_disabled,
        reflective,
        unreadable,
        profile,
    } = *flags;
    // J30005 — a class `ct.sym` places outside the compilation's
    // compact profile (`ClassReader` sets `NOT_IN_PROFILE`).
    if let Some(profile) = profile
        && cx
            .type_decl(tid)
            .profile(cx.db())
            .is_some_and(|p| p > profile.value())
    {
        out.push(Diagnostic::with_args(
            DiagnosticKind::NotInProfile,
            name,
            [qualified_name(cx, tid), SmolStr::new(profile.name())],
        ));
    }
    if proprietary && is_proprietary(cx, tid) {
        out.push(Diagnostic::with_args(
            DiagnosticKind::InternalProprietaryApiUse,
            name,
            [qualified_name(cx, tid)],
        ));
    }
    let decl = cx.type_decl(tid);
    // A class whose class file javac rejects is `cant.access` where it
    // is named (`ClassReader`'s `BadClassFile`).
    if unreadable
        && let Some(reason) =
            vlie_declaration_index::class_file_unreadable(cx.db(), tid, cx.file().file_id(cx.db()))
    {
        out.push(Diagnostic::with_args(
            DiagnosticKind::ClassFileUnreadable,
            name,
            [qualified_name(cx, tid), reason],
        ));
    }
    let preview_kind = match decl.preview_api(cx.db()) {
        vlie_binary_declarations::PreviewApi::Preview if preview_disabled => {
            Some(DiagnosticKind::PreviewApiDisabled)
        }
        vlie_binary_declarations::PreviewApi::Reflective if reflective => {
            Some(DiagnosticKind::PreviewApiReflectiveUse)
        }
        _ => None,
    };
    if let Some(kind) = preview_kind {
        out.push(Diagnostic::with_args(kind, name, [qualified_name(cx, tid)]));
    }
    let deprecation = decl.deprecation(cx.db());
    let kind = match deprecation {
        Deprecation::ForRemoval if removal => DiagnosticKind::ForRemovalApiUse,
        Deprecation::Deprecated if ordinary => DiagnosticKind::DeprecatedApiUse,
        _ => return,
    };
    let fqn = tid.fqn(cx.db());
    if let DeclOrigin::Source(file) = tid.origin(cx.db())
        && cx.declares(file)
        && fqn.class_path.first().map(|s| s.as_str()) == outermost_class(node).as_deref()
    {
        return;
    }
    out.push(Diagnostic::with_args(
        kind,
        name,
        [qualified_name(cx, tid), SmolStr::new(fqn.package.as_str())],
    ));
}

/// J30001 and J30002 at an annotation's element name, as javac's
/// `Annotate.attributeAnnotationNameValuePair` resolves each name to the
/// annotation interface's element and runs `Check.checkDeprecated` on it, at
/// the name, or at the value where the name `value` is elided. The outermost
/// class that declares the element exempts its uses, and an ordinary
/// deprecation's use inside a deprecated declaration is suppressed.
pub struct DeprecatedAnnotationElementCheck;

impl SemanticCheck for DeprecatedAnnotationElementCheck {
    fn name(&self) -> &'static str {
        "DeprecatedAnnotationElementCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ForRemovalApiUse,
            DiagnosticKind::DeprecatedApiUse,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(DeprecatedAnnotationElementVisitor)
    }
}

struct DeprecatedAnnotationElementVisitor;

impl SemanticVisitor for DeprecatedAnnotationElementVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let removal = cx.check_enabled(DiagnosticKind::ForRemovalApiUse);
        let ordinary = cx.check_enabled(DiagnosticKind::DeprecatedApiUse);
        if !removal && !ordinary {
            return;
        }
        let db = cx.db();
        // A field or an enum constant an element value names, which
        // `Annotate` attributes as an expression and checks like any use
        // (`Attr.checkId`): jetty's `@DisabledOnJre({JRE.JAVA_14})`. One of
        // this file's outermost class is exempt (JLS 9.6.4.6).
        for (owner, member_index, name, at) in super::annotation_values::value_members(cx, node) {
            if let DeclOrigin::Source(file) = owner.origin(db)
                && cx.declares(file)
                && owner.fqn(db).class_path.first().map(|s| s.as_str())
                    == outermost_class(node).as_deref()
            {
                continue;
            }
            let kind = match cx.type_decl(owner).member_deprecation(db, member_index) {
                Deprecation::ForRemoval if removal => DiagnosticKind::ForRemovalApiUse,
                Deprecation::Deprecated if ordinary => DiagnosticKind::DeprecatedApiUse,
                _ => continue,
            };
            out.push(Diagnostic::with_args(
                kind,
                at,
                [name, qualified_name(cx, owner)],
            ));
        }
        let elements: Vec<SyntaxNode> = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::ANNOTATION_ELEM)
            .collect();
        if elements.is_empty() {
            return;
        }
        let Some(tid) = super::annotations::annotation_type_ref(node)
            .and_then(|r| cx.resolve_type_ref_at(node, &r))
        else {
            return;
        };
        let decl = cx.type_decl(tid);
        if decl.kind(db) != vlie_declaration_types::DeclKind::AnnotationDecl {
            return;
        }
        // An element of an annotation interface of this file's outermost
        // class is exempt (JLS 9.6.4.6).
        let fqn = tid.fqn(db);
        if let DeclOrigin::Source(file) = tid.origin(db)
            && cx.declares(file)
            && fqn.class_path.first().map(|s| s.as_str()) == outermost_class(node).as_deref()
        {
            return;
        }
        let elided = elements.len() == 1
            && !elements[0]
                .children_with_tokens()
                .any(|t| t.kind() == SyntaxKind::EQ);
        for element in &elements {
            let (name, at) = if elided {
                let Some(value) = element.children().last() else {
                    continue;
                };
                let start = vlie_parse_queries::positioning::javac_expression_position(&value);
                (
                    SmolStr::new_static("value"),
                    rowan::TextRange::new(start, value.text_range().end()),
                )
            } else {
                let Some(name_ref) = element
                    .children()
                    .find(|c| c.kind() == SyntaxKind::NAME_REF)
                else {
                    continue;
                };
                let Some(name) = super::annotations::nameref_ident(&name_ref) else {
                    continue;
                };
                (name, name_ref.text_range())
            };
            let members = decl.members_by_name(db, &vlie_item_tree::Name::new(name.clone()));
            let Some(member) = members.iter().find(|m| {
                matches!(
                    m.kind,
                    vlie_declaration_types::MemberDeclKind::Method { .. }
                )
            }) else {
                continue;
            };
            let kind = match decl.member_deprecation(db, member.member_index) {
                Deprecation::ForRemoval if removal => DiagnosticKind::ForRemovalApiUse,
                Deprecation::Deprecated if ordinary => DiagnosticKind::DeprecatedApiUse,
                _ => continue,
            };
            out.push(Diagnostic::with_args(
                kind,
                at,
                [SmolStr::new(format!("{name}()")), qualified_name(cx, tid)],
            ));
        }
    }
}

/// J30001 and J30002 at the name of a method that overrides a deprecated
/// one, as javac's `Check.checkOverride` reports it through
/// `checkDeprecated`: against the implementation the class's superclass
/// chain gives the method, and against each interface method it overrides
/// that the class implements directly or no superclass implements
/// (`vlie_inference_bodies::deprecation_checked_overrides`). A deprecation for removal
/// is reported whatever the overriding method is; an ordinary one only when
/// neither the method nor a declaration around it is deprecated. An
/// overridden method of the same outermost class is exempt (JLS 9.6.4.6).
pub struct DeprecatedOverrideCheck;

impl SemanticCheck for DeprecatedOverrideCheck {
    fn name(&self) -> &'static str {
        "DeprecatedOverrideCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ForRemovalApiUse,
            DiagnosticKind::DeprecatedApiUse,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(DeprecatedOverrideVisitor)
    }
}

struct DeprecatedOverrideVisitor;

impl SemanticVisitor for DeprecatedOverrideVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let removal = cx.check_enabled(DiagnosticKind::ForRemovalApiUse);
        let ordinary = cx.check_enabled(DiagnosticKind::DeprecatedApiUse);
        if !removal && !ordinary {
            return;
        }
        let Some(class) =
            vlie_analysis_semantic_context::semantic::common::declared_class(cx, node)
        else {
            return;
        };
        let lints = (removal, ordinary);
        let declared_here = match class.origin(db) {
            DeclOrigin::Source(f) => cx.declares(f),
            DeclOrigin::Local { .. } => true,
            _ => false,
        };
        if declared_here
            && let Some(keyword) = vlie_parse_queries::positioning::declaration_keyword(node)
        {
            report_deprecated_inherited_implementations(
                cx,
                class,
                keyword.text_range(),
                lints,
                out,
            );
        }
        match class.origin(db) {
            DeclOrigin::Source(f) if cx.declares(f) => {
                let Some(item) =
                    vlie_analysis_semantic_context::semantic::common::class_item_of(cx, class)
                else {
                    return;
                };
                let names = vlie_hir_queries::decl_name_ranges(db, cx.file());
                let own_decl = cx.type_decl(class);
                let methods = item
                    .members
                    .iter()
                    .enumerate()
                    .filter_map(|(index, member)| {
                        let vlie_item_tree::MemberItem::Method(f) = member else {
                            return None;
                        };
                        let at = *names.get(f.ast_id.0 as usize)?;
                        let own = own_decl.member_deprecation(db, index as u32);
                        Some((index as u32, f.clone(), at, own))
                    });
                let is_enum = item.kind == vlie_item_tree::ClassKind::Enum;
                report_deprecated_overrides(cx, node, class, is_enum, methods, lints, out);
            }
            // A local class's methods override as a member class's do; its
            // members are read from its declaration, in member order.
            DeclOrigin::Local { .. } => {
                let Some(body) = node
                    .children()
                    .find(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
                else {
                    return;
                };
                let is_enum = node.kind() == SyntaxKind::ENUM_DECL;
                let methods = declared_methods(cx, class, &body);
                report_deprecated_overrides(cx, node, class, is_enum, methods, lints, out);
            }
            _ => {}
        }
    }

    /// An anonymous class's methods override as a named class's do, a use
    /// javac reports at the class body's `{`. The superclass constructor its
    /// creation selects is the HIR tier's.
    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let removal = cx.check_enabled(DiagnosticKind::ForRemovalApiUse);
        let ordinary = cx.check_enabled(DiagnosticKind::DeprecatedApiUse);
        if !removal && !ordinary {
            return;
        }
        let root = cx.cst_root();
        for anonymous in vlie_analysis_semantic_context::semantic::anonymous_classes(cx) {
            // An anonymous class's methods override as a named class's do,
            // `Check.checkOverride` running on each as `attribClass` does.
            // The position is the class body's `{`, or an enum constant's
            // name.
            if let Some(creation) = root.covering_element(anonymous.at).parent().and_then(|p| {
                p.ancestors()
                    .find(|a| matches!(a.kind(), SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT))
            }) && let Some(class_body) = creation
                .children()
                .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
            {
                report_deprecated_inherited_implementations(
                    cx,
                    anonymous.class,
                    anonymous.at,
                    (removal, ordinary),
                    out,
                );
                let methods = declared_methods(cx, anonymous.class, &class_body);
                report_deprecated_overrides(
                    cx,
                    &creation,
                    anonymous.class,
                    false,
                    methods,
                    (removal, ordinary),
                    out,
                );
            }
        }
    }
}

/// J30005 at an import: javac's `TypeEnter` attributes the type every import
/// names, the imported type, a static import's class or an on-demand
/// import's class, and `Attr.checkId` runs `Check.checkProfile` on it.
///
/// J30001 and J30002 at an import's qualifier: `TypeEnter.doImport` first
/// attributes the qualifier, the names before the last of a single-type or
/// static import and every name of an on-demand import, with
/// `Attr.attribImportQualifier`, outside the `importSuppression` that
/// `attribImportType` sets for the imported type alone, so each class the
/// qualifier selects is checked for deprecation (`Check.checkDeprecated`).
/// Below release 9 that suppression is off, so a single-type import's whole
/// name is checked again, the imported type included.
///
/// J30003 at every class an import selects, the imported type included,
/// which `Check.checkSunAPI` reports whatever the import suppresses.
pub struct ProfileImportCheck;

impl SemanticCheck for ProfileImportCheck {
    fn name(&self) -> &'static str {
        "ProfileImportCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::NotInProfile,
            DiagnosticKind::ForRemovalApiUse,
            DiagnosticKind::DeprecatedApiUse,
            DiagnosticKind::InternalProprietaryApiUse,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ProfileImportVisitor)
    }
}

struct ProfileImportVisitor;

impl SemanticVisitor for ProfileImportVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::IMPORT_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let profile = vlie_salsa::compact_profile_of(db, cx.file().file_id(db));
        let removal = cx.check_enabled(DiagnosticKind::ForRemovalApiUse);
        let ordinary = cx.check_enabled(DiagnosticKind::DeprecatedApiUse);
        let proprietary = cx.check_enabled(DiagnosticKind::InternalProprietaryApiUse);
        if profile.is_none() && !removal && !ordinary && !proprietary {
            return;
        }
        let tree = vlie_item_tree::queries::item_tree(db, cx.file());
        let spans = vlie_item_tree::queries::import_spans(db, cx.file());
        let Some((import, _)) = tree
            .imports
            .iter()
            .zip(spans.iter())
            .find(|(_, at)| node.text_range().contains_range(at.span))
        else {
            return;
        };
        // The names of the type the import attributes, and how many of them
        // its qualifier holds.
        let (type_path, qualifier_len): (&[vlie_item_tree::Name], usize) = match import {
            vlie_item_tree::ImportItem::Named { path, .. } => (path, path.len().saturating_sub(1)),
            vlie_item_tree::ImportItem::Star { path, .. }
            | vlie_item_tree::ImportItem::StaticNamed { path, .. }
            | vlie_item_tree::ImportItem::StaticStar { path, .. } => (path, path.len()),
            vlie_item_tree::ImportItem::Module { .. } => return,
        };
        let fim = vlie_name_resolution::import_map::file_import_map(db, cx.file());
        let names: Vec<_> = node
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| t.kind() == SyntaxKind::IDENT)
            .collect();
        let root = node.ancestors().last().unwrap_or_else(|| node.clone());
        // The class the first `len` names of the path spell, and where javac
        // reports a selection of its last name.
        let class_at = |len: usize| {
            let (name, qualifier) = type_path[..len].split_last()?;
            let type_ref = vlie_item_tree::TypeRef::named(qualifier, name.clone());
            let tid = vlie_name_resolution::resolve_type_ref_to_id(db, &fim, &type_ref)?;
            let last = names.get(len - 1)?;
            Some((
                tid,
                vlie_parse_queries::positioning::member_selection(&root, last.text_range()),
            ))
        };
        if let Some(profile) = profile
            && let Some((tid, at)) = class_at(type_path.len())
            && cx
                .type_decl(tid)
                .profile(db)
                .is_some_and(|p| p > profile.value())
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::NotInProfile,
                at,
                [qualified_name(cx, tid), SmolStr::new(profile.name())],
            ));
        }
        // J30003 at each class the import selects, the imported type
        // included: `TypeEnter` attributes each with `Attr.checkId`, whose
        // `Check.checkSunAPI` no import suppression reaches.
        if proprietary {
            vlie_runtime::counters::record_check(DiagnosticKind::InternalProprietaryApiUse);
            for len in 1..=type_path.len() {
                if let Some((tid, at)) = class_at(len)
                    && is_proprietary(cx, tid)
                {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::InternalProprietaryApiUse,
                        at,
                        [qualified_name(cx, tid)],
                    ));
                }
            }
        }
        if !removal && !ordinary {
            return;
        }
        // Below release 9 the import suppression is off (javac's
        // `DEPRECATION_ON_IMPORT`, before JEP 211), so `attribImportType`
        // checks the whole name a single-type import attributes as well:
        // each class along it, the imported type included, and so the
        // qualifier's classes a second time.
        let elided = vlie_core::JavaFeature::ImportDeprecationElided
            .status(vlie_salsa::resolve_target_versions(db, cx.file().file_id(db)).java)
            == vlie_core::FeatureStatus::Final;
        let whole = match import {
            vlie_item_tree::ImportItem::Named { .. } if !elided => type_path.len(),
            _ => 0,
        };
        // javac checks the imports, the qualifier's classes and the whole
        // name alike, while it enters the compilation's classes
        // (`TypeEnter`'s imports phase), before it has attributed every
        // source class's `@Deprecated`: `HeaderPhase` marks an annotated
        // class of the same compilation deprecated only once its file's
        // turn comes, an order Vlie doesn't know. javac 25.0.5 warns on
        // `import static p.Dep.f` when `p/Dep.java` comes first on its
        // command line and not when the importing file does. A class javac
        // reads from a class file, the JDK's or another compilation's
        // output, is known deprecated, and so is a source class whose doc
        // comment before its first token carries `@deprecated`, which
        // javac's parser marks before any class is entered; only those are
        // reported.
        let known_at_import = |tid: vlie_salsa::TypeId<'_>| {
            vlie_salsa::javac_reads_class_file(db, tid, cx.file().file_id(db))
                || cx.type_decl(tid).deprecated_by_doc(db)
        };
        for len in (1..=qualifier_len).chain(1..=whole) {
            let Some((tid, at)) = class_at(len) else {
                continue;
            };
            if !known_at_import(tid) {
                continue;
            }
            let kind = match cx.type_decl(tid).deprecation(db) {
                Deprecation::ForRemoval if removal => DiagnosticKind::ForRemovalApiUse,
                Deprecation::Deprecated if ordinary => DiagnosticKind::DeprecatedApiUse,
                _ => continue,
            };
            out.push(Diagnostic::with_args(
                kind,
                at,
                [
                    qualified_name(cx, tid),
                    SmolStr::new(tid.fqn(db).package.as_str()),
                ],
            ));
        }
    }
}

/// J15017 when `@java.lang.Deprecated` annotates a declaration that no use can
/// observe: a local variable (including a `for` variable, an enhanced `for`
/// variable, or a try-with-resources resource), a formal or lambda parameter,
/// an exception parameter, or the package declaration of a `package-info.java`
/// (JLS 9.6.4.6). Resolves annotation identity semantically so a shadowed
/// `@interface Deprecated` is never flagged.
pub struct IneffectiveDeprecatedAnnotationCheck;

impl SemanticCheck for IneffectiveDeprecatedAnnotationCheck {
    fn name(&self) -> &'static str {
        "IneffectiveDeprecatedAnnotationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::IneffectiveDeprecatedAnnotation]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(IneffectiveDeprecatedAnnotationVisitor)
    }
}

struct IneffectiveDeprecatedAnnotationVisitor;

fn has_java_deprecated_annotation(node: &SyntaxNode, cx: &SemanticContext<'_>) -> bool {
    let db = cx.db();
    modifier_annotations(node).any(|a| {
        let names: Vec<SmolStr> = a
            .syntax()
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .filter_map(|n| ident(&n))
            .collect();
        let Some((name, qualifier)) = names.split_last() else {
            return false;
        };
        let type_ref = vlie_item_tree::TypeRef::named(
            qualifier
                .iter()
                .map(|q| vlie_item_tree::Name::new(q.clone()))
                .collect::<Vec<_>>(),
            vlie_item_tree::Name::new(name.clone()),
        );
        cx.resolve_type_ref_at(node, &type_ref).is_some_and(|tid| {
            tid.fqn(db)
                .is_annotation(WellKnownAnnotation::JavaDeprecated)
        })
    })
}

fn first_ident_token(node: &SyntaxNode) -> Option<vlie_parse_queries::SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

impl SemanticVisitor for IneffectiveDeprecatedAnnotationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::PACKAGE_DECL,
            SyntaxKind::LOCAL_VAR_DECL,
            SyntaxKind::PARAM,
            SyntaxKind::CATCH_CLAUSE,
            SyntaxKind::FOR_EACH_STMT,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let kind = DiagnosticKind::IneffectiveDeprecatedAnnotation;
        if !cx.check_enabled(kind) {
            return;
        }
        vlie_runtime::counters::record_check(kind);
        if node.kind() == SyntaxKind::PACKAGE_DECL {
            if cx.file().path(db).rsplit('/').next() != Some("package-info.java") {
                return;
            }
            if !has_java_deprecated_annotation(node, cx) {
                return;
            }
            let Some(last) = node
                .children()
                .filter(|c| c.kind() == SyntaxKind::NAME_REF)
                .last()
                .and_then(|n| first_ident_token(&n))
            else {
                return;
            };
            let at = vlie_parse_queries::positioning::member_selection(
                &cx.cst_root(),
                last.text_range(),
            );
            out.push(Diagnostic::with_args(
                kind,
                at,
                [SmolStr::new_static("package declaration")],
            ));
            return;
        }
        if !has_java_deprecated_annotation(node, cx) {
            return;
        }
        let (names, what): (Vec<vlie_parse_queries::SyntaxToken>, &'static str) = match node.kind()
        {
            SyntaxKind::CATCH_CLAUSE | SyntaxKind::FOR_EACH_STMT => (
                node.children()
                    .find(|c| c.kind() == SyntaxKind::NAME)
                    .and_then(|n| first_ident_token(&n))
                    .into_iter()
                    .collect(),
                if node.kind() == SyntaxKind::CATCH_CLAUSE {
                    "catch parameter"
                } else {
                    "local variable"
                },
            ),
            SyntaxKind::PARAM => (
                node.children()
                    .find(|c| c.kind() == SyntaxKind::NAME)
                    .and_then(|n| first_ident_token(&n))
                    .into_iter()
                    .collect(),
                "parameter",
            ),
            _ => (
                node.children()
                    .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                    .filter_map(|d| d.children().find(|c| c.kind() == SyntaxKind::NAME))
                    .filter_map(|n| first_ident_token(&n))
                    .collect(),
                "local variable",
            ),
        };
        for name in names {
            out.push(Diagnostic::with_args(
                kind,
                name.text_range(),
                [SmolStr::new_static(what)],
            ));
        }
    }
}

/// The methods a local or anonymous class declares, with their member
/// indexes and the ranges of their names in `body`, the class body that
/// declares them. Their own deprecation is the `deprecation` suppression
/// scope a deprecated declaration has (`crate::suppression`).
fn declared_methods<'db>(
    cx: &SemanticContext<'db>,
    class: vlie_salsa::TypeId<'db>,
    body: &SyntaxNode,
) -> Vec<(
    u32,
    vlie_item_tree::FunctionItem,
    rowan::TextRange,
    Deprecation,
)> {
    let Some(methods) = vlie_hir_queries::local_or_anon_methods(cx.db(), class) else {
        return Vec::new();
    };
    let names = body
        .children()
        .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
        .filter_map(|m| m.children().find(|c| c.kind() == SyntaxKind::NAME))
        .filter_map(|n| {
            n.children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
        });
    // Both run in declaration order; a name that doesn't match the method
    // it pairs with leaves the class unchecked rather than misplaced.
    let paired: Vec<_> = methods
        .into_iter()
        .zip(names)
        .map(|((index, f), name)| (name.text() == f.name.as_str(), index, f, name.text_range()))
        .collect();
    if paired.iter().any(|(same, ..)| !same) {
        return Vec::new();
    }
    paired
        .into_iter()
        .map(|(_, index, f, at)| (index, f, at, Deprecation::None))
        .collect()
}

/// J30001 and J30002 for each of `methods`, the instance methods `class`
/// declares, that overrides a deprecated method; `decl` is the class's
/// declaration or creation, whose outermost class exempts the methods it
/// declares (JLS 9.6.4.6).
fn report_deprecated_overrides<'db>(
    cx: &SemanticContext<'db>,
    decl: &SyntaxNode,
    class: vlie_salsa::TypeId<'db>,
    is_enum: bool,
    methods: impl IntoIterator<
        Item = (
            u32,
            vlie_item_tree::FunctionItem,
            rowan::TextRange,
            Deprecation,
        ),
    >,
    (removal, ordinary): (bool, bool),
    out: &mut Vec<Diagnostic>,
) {
    let db = cx.db();
    let file_id = cx.file().file_id(db);
    let outermost = outermost_class(decl);
    // The closure is read once for the class, and only when it declares an
    // instance method to check.
    let mut overrides = None;
    for (index, f, at, own) in methods {
        if f.modifiers.contains(vlie_item_tree::Modifiers::STATIC) {
            continue;
        }
        // An enum's `finalize()` overrides `Enum`'s final one, which
        // `checkOverride` reports as `enum.no.finalize` (J14022) and checks
        // no further.
        if is_enum && f.name.as_str() == "finalize" && f.params.is_empty() {
            continue;
        }
        let checked = overrides.get_or_insert_with(|| {
            vlie_inference_bodies::deprecation_checked_overrides(db, file_id, class)
        });
        for &(owner, overridden) in checked.get(&index).into_iter().flatten() {
            let kind = match cx.type_decl(owner).member_deprecation(db, overridden) {
                Deprecation::ForRemoval if removal => DiagnosticKind::ForRemovalApiUse,
                Deprecation::Deprecated if ordinary && own == Deprecation::None => {
                    DiagnosticKind::DeprecatedApiUse
                }
                _ => continue,
            };
            let same_outermost = matches!(owner.origin(db), DeclOrigin::Source(f) if cx.declares(f))
                && owner.fqn(db).class_path.first().map(|s| s.as_str()) == outermost.as_deref();
            if same_outermost {
                continue;
            }
            out.push(Diagnostic::with_args(
                kind,
                at,
                [
                    SmolStr::new(format!("{}()", f.name.as_str())),
                    qualified_name(cx, owner),
                ],
            ));
        }
    }
}

/// J30001 and J30002 at `at`, the class's keyword or an anonymous class
/// body's `{`, for each deprecated abstract method of an interface `class`
/// names directly that a method it inherits from a superclass implements:
/// javac's `Check.checkImplementations` runs `checkOverride` on the pair,
/// whose `checkDeprecated` reports the abstract method where the class is
/// declared, as no tree of the class declares the implementation. An
/// ordinary deprecation is reported only when the implementation isn't
/// deprecated, and a deprecated declaration around the class suppresses it
/// (`crate::suppression`); a deprecation for removal always. A pair whose two methods share an outermost class is
/// exempt (JLS 9.6.4.6).
fn report_deprecated_inherited_implementations<'db>(
    cx: &SemanticContext<'db>,
    class: vlie_salsa::TypeId<'db>,
    at: rowan::TextRange,
    (removal, ordinary): (bool, bool),
    out: &mut Vec<Diagnostic>,
) {
    let db = cx.db();
    let file_id = cx.file().file_id(db);
    for pair in vlie_inference_bodies::inherited_interface_implementations(db, file_id, class) {
        let abstract_decl = cx.type_decl(pair.abstract_owner);
        let kind = match abstract_decl.member_deprecation(db, pair.abstract_index) {
            Deprecation::ForRemoval if removal => DiagnosticKind::ForRemovalApiUse,
            Deprecation::Deprecated
                if ordinary
                    && cx.type_decl(pair.owner).member_deprecation(db, pair.index)
                        == Deprecation::None =>
            {
                DiagnosticKind::DeprecatedApiUse
            }
            _ => continue,
        };
        let (a, b) = (pair.owner.fqn(db), pair.abstract_owner.fqn(db));
        if a.package == b.package && a.class_path.first() == b.class_path.first() {
            continue;
        }
        let Some(name) = abstract_decl
            .members(db)
            .iter()
            .find(|m| m.member_index == pair.abstract_index)
            .map(|m| m.name.clone())
        else {
            continue;
        };
        out.push(Diagnostic::with_args(
            kind,
            at,
            [
                SmolStr::new(format!("{}()", name.as_str())),
                qualified_name(cx, pair.abstract_owner),
            ],
        ));
    }
}

/// See [`vlie_declaration_index::is_internal_proprietary`].
fn is_proprietary(cx: &SemanticContext<'_>, tid: vlie_salsa::TypeId<'_>) -> bool {
    vlie_declaration_index::is_internal_proprietary(cx.db(), tid, cx.file().file_id(cx.db()))
}

/// `tid`'s qualified name, `p.Old`.
pub fn qualified_name(cx: &SemanticContext<'_>, tid: vlie_salsa::TypeId<'_>) -> SmolStr {
    let fqn = tid.fqn(cx.db());
    let classes = fqn.class_path.join(".");
    if fqn.package.is_empty() {
        SmolStr::from(classes)
    } else {
        SmolStr::from(format!("{}.{classes}", fqn.package))
    }
}

/// The range of the last name a class type spells with the `.` that selects
/// it, `.Old` in `p.Old`, where javac reports the use (ADR-0531), or `Old`
/// alone when the type is a simple name.
fn last_name(node: &SyntaxNode) -> Option<rowan::TextRange> {
    let name = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .last()
        .and_then(|n| {
            n.children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
        })
        .map(|t| t.text_range())?;
    let root = node.ancestors().last().unwrap_or_else(|| node.clone());
    Some(vlie_parse_queries::positioning::member_selection(
        &root, name,
    ))
}

/// The simple name of the outermost class declaration around `node`.
fn outermost_class(node: &SyntaxNode) -> Option<SmolStr> {
    node.ancestors()
        .filter(|a| is_type_declaration(a.kind()))
        .last()
        .and_then(|decl| decl.children().find(|c| c.kind() == SyntaxKind::NAME))
        .and_then(|name| ident(&name))
}

/// The identifier a name node holds, without the trivia before it.
pub fn ident(node: &SyntaxNode) -> Option<SmolStr> {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

pub fn is_type_declaration(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
    )
}
