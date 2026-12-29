// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J04005 at a type reference to a classpath class whose class file is
//! malformed or newer than javac reads, which javac reports as `cant.access`
//! (REQ-9774): a qualified name such as `com.example.Bad`, and a simple name
//! that reaches the class through an import or its own package. The import
//! map reports the single-type import itself. J04006 at a type reference
//! qualified by a package whose class isn't `public`.

use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;
use vlie_salsa::DeclOrigin;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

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
        if super::in_unread_permits_clause(node, cx) {
            return;
        }
        let type_ref = vlie_def::java_type_ref(node);
        if !matches!(type_ref.unannotated(), TypeRef::Named { .. }) {
            return;
        }
        // A simple name is first a type variable of an enclosing declaration,
        // then a member type of an enclosing class, and only then a class an
        // import or the package names (JLS 6.4.1).
        let Some(tid) = cx.resolve_type_ref_at(node, &type_ref) else {
            return;
        };
        if !matches!(tid.origin(cx.db()), DeclOrigin::Bytecode) {
            return;
        }
        if vlie_def::classpath_class_corrupt(cx.db(), cx.file().file_id(cx.db()), tid) {
            out.push(Diagnostic::new(
                DiagnosticKind::CannotAccessClassFile,
                node.text_range(),
            ));
        }
    }
}

/// J04006 at a type named by its package-qualified name, `p.C`, whose own
/// access keeps it in its package (JLS 6.6.1): a top-level class that isn't
/// `public`, named from another package. A simple name is left to name
/// resolution, which reads what an import makes visible, and a member type
/// to the member access rules.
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
        if super::in_unread_permits_clause(node, cx) {
            return;
        }
        let type_ref = vlie_def::java_type_ref(node);
        let TypeRef::Named {
            qualifier, name, ..
        } = type_ref.unannotated()
        else {
            return;
        };
        if qualifier.is_empty() {
            return;
        }
        let written_package = qualifier
            .iter()
            .map(|q| q.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let db = cx.db();
        let fim = cx.import_map();
        let Some(tid) = vlie_resolve::resolve_type_ref_to_id(db, &fim, &type_ref) else {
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
        if visibility != vlie_def::Visibility::PackagePrivate {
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
