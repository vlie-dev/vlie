// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deprecated overrides, compact-profile imports, and ineffective `@Deprecated` checks.

use smol_str::{SmolStr, format_smolstr};
use vlie_binary_declarations::Deprecation;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::ast::java::modifier_annotations;
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_salsa::{DeclOrigin, WellKnownAnnotation};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::{is_proprietary, outermost_class, qualified_name};

/// J30001 / J30002 — a method that overrides or implements a deprecated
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
        let Some(type_ref) = crate::annotations::annotation_type_ref(a.syntax()) else {
            return false;
        };
        if crate::annotations::local_annotation_in_scope(cx, a.syntax(), &type_ref) {
            return false;
        }
        vlie_analysis_semantic_context::semantic::common::resolve_class_including_local(
            cx,
            a.syntax(),
            &type_ref,
        )
        .is_some_and(|tid| {
            tid.fqn(db)
                .is_annotation(WellKnownAnnotation::JavaDeprecated)
        })
    })
}

pub(super) fn first_ident_token(node: &SyntaxNode) -> Option<vlie_parse_queries::SyntaxToken> {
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
/// declares them, and whether each method is itself deprecated.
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
    let Some(declaration) = body.parent() else {
        return Vec::new();
    };
    let Some(methods) = vlie_analysis_semantic_context::semantic::common::java_declared_methods(
        cx,
        class,
        &declaration,
    ) else {
        return Vec::new();
    };
    methods
        .into_iter()
        .filter_map(|(index, method, syntax)| {
            let name = syntax.children().find(|c| c.kind() == SyntaxKind::NAME)?;
            let at = first_ident_token(&name)?.text_range();
            let own = if method
                .modifiers
                .contains(vlie_item_tree::Modifiers::DEPRECATED_BY_DOC)
                || has_java_deprecated_annotation(&syntax, cx)
            {
                Deprecation::Deprecated
            } else {
                Deprecation::None
            };
            Some((index, method, at, own))
        })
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
                    format_smolstr!("{}()", f.name.as_str()),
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
/// (`vlie_analysis_suppression`); a deprecation for removal always. A pair whose two methods share an outermost class is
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
                format_smolstr!("{}()", name.as_str()),
                qualified_name(cx, pair.abstract_owner),
            ],
        ));
    }
}
