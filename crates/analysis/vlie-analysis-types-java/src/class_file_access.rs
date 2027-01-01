// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J04005 at a type reference to a classpath class whose class file is
//! missing, unreadable or malformed, which javac reports as `cant.access`
//! (REQ-9774): a qualified name such as `com.example.Bad`, and a simple name
//! that reaches the class through an import or its own package. The import
//! map reports the single-type import itself. J04006 at a type reference to a
//! class whose own access keeps it from the file.

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{TypeRef, Visibility};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::DeclOrigin;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::last_ident;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J04005 at a qualified Java type reference to an unreadable class file.
pub struct ClassFileAccessCheck;

impl SemanticCheck for ClassFileAccessCheck {
    fn name(&self) -> &'static str {
        "ClassFileAccessCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::CannotAccessClassFile]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ClassFileAccessVisitor)
    }
}

struct ClassFileAccessVisitor;

impl SemanticVisitor for ClassFileAccessVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // A nested class type is a qualifier of its parent, which reads it.
        if node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::CLASS_TYPE)
            || vlie_analysis_declarations_java::in_unread_permits_clause(node, cx)
        {
            return;
        }
        let type_ref = vlie_item_tree::java_type_ref(node);
        let TypeRef::Named {
            qualifier, name, ..
        } = type_ref.unannotated()
        else {
            return;
        };
        let len = qualifier.len() + 1;
        // A simple name is first a type variable of an enclosing declaration,
        // then a member type of an enclosing class, and only then a class an
        // import or the package names (JLS 6.4.1).
        let file = cx.file().file_id(cx.db());
        let Some(end) = vlie_name_resolution::uncompletable_prefix(cx.db(), file, len, |end| {
            if end == len {
                return cx.resolve_type_ref_at(node, &type_ref);
            }
            let prefix = TypeRef::named(&qualifier[..end - 1], qualifier[end - 1].clone());
            cx.resolve_type_ref_at(node, &prefix)
        }) else {
            return;
        };
        let names: Vec<_> = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .map(|c| c.text_range())
            .collect();
        let dots: Vec<_> = node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| t.kind() == SyntaxKind::DOT)
            .map(|t| t.text_range().start())
            .collect();
        // javac reports at the `.` that selects the class's name. A name
        // whose qualifier nests has no range of its own for each part.
        let written = names.len() == len && !name.as_str().is_empty();
        let range = match names.get(end - 1) {
            Some(last) if written && end < len => {
                rowan::TextRange::new(node.text_range().start(), last.end())
            }
            _ => node.text_range(),
        };
        let diagnostic = Diagnostic::new(DiagnosticKind::CannotAccessClassFile, range);
        out.push(match end.checked_sub(2).and_then(|dot| dots.get(dot)) {
            Some(&dot) if written => diagnostic.with_reported_at(dot),
            _ => diagnostic,
        });
    }
}

/// J04006 at a type whose own access keeps it from the file (JLS 6.6.1): a
/// top-level class that isn't `public`, named from another package by its
/// package-qualified name `p.C`, and a class a single-type import binds to a
/// simple name although the file can't use it. A member type named through
/// its class is left to the member access rules.
pub struct InaccessibleTypeUseCheck;

impl SemanticCheck for InaccessibleTypeUseCheck {
    fn name(&self) -> &'static str {
        "InaccessibleTypeUseCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::InaccessibleType]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(InaccessibleTypeUseVisitor)
    }
}

struct InaccessibleTypeUseVisitor;

impl SemanticVisitor for InaccessibleTypeUseVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if vlie_analysis_declarations_java::in_unread_permits_clause(node, cx) {
            return;
        }
        let type_ref = vlie_item_tree::java_type_ref(node);
        let TypeRef::Named {
            qualifier, name, ..
        } = type_ref.unannotated()
        else {
            return;
        };
        if qualifier.is_empty() {
            out.extend(imported_out_of_reach(node, name.as_str(), &type_ref, cx));
            return;
        }
        let written_package = qualifier
            .iter()
            .map(|q| q.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let db = cx.db();
        let fim = cx.import_map();
        let Some(tid) = vlie_name_resolution::resolve_type_ref_to_id(db, &fim, &type_ref) else {
            return;
        };
        let fqn = tid.fqn(db);
        // Only a top-level class its package qualifies.
        if fqn.class_path.len() != 1 || fqn.package.as_str() != written_package {
            return;
        }
        if !matches!(tid.origin(db), DeclOrigin::Source(_) | DeclOrigin::Bytecode) {
            return;
        }
        let visibility = cx.type_decl(tid).visibility(db);
        if visibility != Visibility::PackagePrivate {
            return;
        }
        let from_package = fim
            .package
            .as_ref()
            .map(|p| {
                p.segments()
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(".")
            })
            .unwrap_or_default();
        if fqn.package.as_str() == from_package {
            return;
        }
        out.push(Diagnostic::with_args(
            DiagnosticKind::InaccessibleType,
            node.text_range(),
            [
                smol_str::SmolStr::new(name.as_str()),
                smol_str::SmolStr::new("package-private"),
            ],
        ));
    }
}

/// J04006 at the simple name `name` a single-type import binds to a class the
/// place of `node` can't use. A `private` member class is in reach inside the
/// top-level class around it, and a `protected` one inside a class that
/// inherits it.
fn imported_out_of_reach(
    node: &SyntaxNode,
    name: &str,
    type_ref: &TypeRef,
    cx: &SemanticContext<'_>,
) -> Option<Diagnostic> {
    let db = cx.db();
    let fim = cx.import_map();
    let imported = fim.explicit.get(name)?.iter().find_map(|t| match t {
        vlie_name_resolution::ImportTarget::Type(tid) => Some(*tid),
        _ => None,
    })?;
    if cx.resolve_type_ref_at(node, type_ref) != Some(imported) {
        return None;
    }
    let fqn = imported.fqn(db);
    let from_package = fim.package.as_ref().map_or_else(String::new, |p| {
        let segments: Vec<&str> = p
            .segments()
            .iter()
            .map(vlie_item_tree::Name::as_str)
            .collect();
        segments.join(".")
    });
    let same_package = fqn.package.as_str() == from_package;
    // The names of the classes around the reference, outermost first.
    let mut around: Vec<smol_str::SmolStr> = node
        .ancestors()
        .filter(|n| vlie_analysis_annotations_java::deprecation::is_type_declaration(n.kind()))
        .filter_map(|n| n.children().find(|c| c.kind() == SyntaxKind::NAME))
        .filter_map(|name| last_ident(&name))
        .collect();
    around.reverse();
    let access = match cx.type_decl(imported).visibility(db) {
        Visibility::Private
            if fqn.class_path.len() > 1
                && !(same_package && around.first() == fqn.class_path.first()) =>
        {
            "private"
        }
        Visibility::Private | Visibility::PackagePrivate if !same_package => "package-private",
        Visibility::Protected
            if !same_package
                && !(1..=around.len()).any(|depth| {
                    vlie_name_resolution::class_inherits_member_type(
                        db,
                        &fim,
                        &around[..depth],
                        name,
                    )
                }) =>
        {
            "protected"
        }
        _ => return None,
    };
    Some(Diagnostic::with_args(
        DiagnosticKind::InaccessibleType,
        node.text_range(),
        [
            smol_str::SmolStr::new(name),
            smol_str::SmolStr::new_static(access),
        ],
    ))
}
