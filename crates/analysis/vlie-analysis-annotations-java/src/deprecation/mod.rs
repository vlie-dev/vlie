// SPDX-FileCopyrightText: 2027 Vlie Development Team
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

use smol_str::{SmolStr, format_smolstr};
use vlie_binary_declarations::Deprecation;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::DeclOrigin;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

mod overrides_and_profiles;

use self::overrides_and_profiles::first_ident_token;
pub use self::overrides_and_profiles::{
    DeprecatedOverrideCheck, IneffectiveDeprecatedAnnotationCheck, ProfileImportCheck,
};

/// Deprecation, preview, compact-profile, internal-proprietary, and unreadable
/// class-file checks at declaration type positions and annotation class literals.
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
        &[
            SyntaxKind::CLASS_TYPE,
            SyntaxKind::CLASS_LITERAL_EXPR,
            SyntaxKind::ANNOTATION,
        ]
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
        if node.kind() == SyntaxKind::ANNOTATION && !crate::annotations::attributed_by_javac(node) {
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
        let in_ignored_header = node.ancestors().any(|a| {
            a.kind() == SyntaxKind::IMPORT_DECL
                || (a.kind() == SyntaxKind::PACKAGE_DECL
                    && (node.kind() != SyntaxKind::ANNOTATION
                        || cx.file().path(cx.db()).rsplit('/').next() != Some("package-info.java")))
        });
        if in_ignored_header || vlie_analysis_declarations_java::in_unread_permits_clause(node, cx)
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
        let selected = match node.kind() {
            SyntaxKind::CLASS_LITERAL_EXPR => literal_classes(node, cx),
            SyntaxKind::ANNOTATION => annotation_classes(node, cx),
            _ => selected_classes(node, cx),
        };
        for (tid, name) in selected {
            check_type_use(node, cx, &flags, tid, name, out);
        }
    }
}

/// Each class an annotation's type name selects, including any qualifying
/// classes (`@OldOuter.InnerAnn`), at the identifier or `.` member selection
/// where javac's `Attr.checkId` reports it.
fn annotation_classes<'db>(
    node: &SyntaxNode,
    cx: &SemanticContext<'db>,
) -> Vec<(vlie_salsa::TypeId<'db>, rowan::TextRange)> {
    let mut selected = Vec::new();
    let Some(vlie_item_tree::TypeRef::Named {
        qualifier, name, ..
    }) = crate::annotations::annotation_type_ref(node)
    else {
        return selected;
    };
    let path: Vec<vlie_item_tree::Name> = qualifier.iter().chain([&name]).cloned().collect();
    let mut written = Vec::new();
    for child in node.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::L_PAREN => break,
            rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                if let Some(ident) = first_ident_token(&n) {
                    written.push(ident);
                }
            }
            _ => {}
        }
    }
    let root = node.ancestors().last().unwrap_or_else(|| node.clone());
    if let Some(offset) = path.len().checked_sub(written.len()) {
        for (i, token) in written.iter().enumerate() {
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
    selected
}

/// Each class an expression-shaped class literal selects, including its
/// qualifying classes. Array literals hold a class type, already visited
/// by the ordinary type-use check; primitive and void literals name no class.
fn literal_classes<'db>(
    node: &SyntaxNode,
    cx: &SemanticContext<'db>,
) -> Vec<(vlie_salsa::TypeId<'db>, rowan::TextRange)> {
    let mut selected = Vec::new();
    let mut current = node.children().next();
    while let Some(named) = current {
        if let Some(type_ref) = crate::annotation_values::qualifier_type_ref(&named)
            && let Some(tid) = cx.resolve_type_ref_at(&named, &type_ref)
            && let Some(at) = last_name(&named)
        {
            selected.push((tid, at));
        }
        current = (named.kind() == SyntaxKind::FIELD_ACCESS_EXPR)
            .then(|| named.children().next())
            .flatten();
    }
    selected.reverse();
    selected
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
        for (owner, member_index, name, at) in crate::annotation_values::value_members(cx, node) {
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
        let Some(tid) = crate::annotations::annotation_type_ref(node)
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
                let Some(name) = vlie_analysis_symbols::annotation_syntax::nameref_ident(&name_ref)
                else {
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
                [format_smolstr!("{name}()"), qualified_name(cx, tid)],
            ));
        }
    }
}

/// See [`vlie_declaration_index::is_internal_proprietary`].
pub(super) fn is_proprietary(cx: &SemanticContext<'_>, tid: vlie_salsa::TypeId<'_>) -> bool {
    vlie_declaration_index::is_internal_proprietary(cx.db(), tid, cx.file().file_id(cx.db()))
}

/// `tid`'s qualified name, `p.Old`.
pub fn qualified_name(cx: &SemanticContext<'_>, tid: vlie_salsa::TypeId<'_>) -> SmolStr {
    let fqn = tid.fqn(cx.db());
    let classes = fqn.class_path.join(".");
    if fqn.package.is_empty() {
        SmolStr::from(classes)
    } else {
        format_smolstr!("{}.{classes}", fqn.package)
    }
}

/// The range of the last name a class type spells with the `.` that selects
/// it, `.Old` in `p.Old`, where javac reports the use (ADR-0531), or `Old`
/// alone when the type is a simple name.
pub(super) fn last_name(node: &SyntaxNode) -> Option<rowan::TextRange> {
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
pub(super) fn outermost_class(node: &SyntaxNode) -> Option<SmolStr> {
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

/// Whether `kind` is a Java class, interface, enum, record, or `@interface` declaration.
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
