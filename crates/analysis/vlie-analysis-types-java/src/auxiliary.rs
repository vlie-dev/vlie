// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J04007 `AuxiliaryClassUse`: a type position, a creation or an annotation's
//! name included, that names a top-level class from another source file
//! whose name isn't that file's. A static qualifier in a body, `Helper.v`, is
//! type inference's.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J04007 at a cross-file type, annotation, or cross-compilation import
/// naming an auxiliary top-level class.
pub struct AuxiliaryClassUseCheck;

impl SemanticCheck for AuxiliaryClassUseCheck {
    fn name(&self) -> &'static str {
        "AuxiliaryClassUseCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::AuxiliaryClassUse]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AuxiliaryClassUseVisitor)
    }
}

struct AuxiliaryClassUseVisitor;

impl SemanticVisitor for AuxiliaryClassUseVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_TYPE,
            SyntaxKind::ANNOTATION,
            SyntaxKind::IMPORT_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !cx.check_enabled(DiagnosticKind::AuxiliaryClassUse) {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::AuxiliaryClassUse);
        if node.kind() == SyntaxKind::IMPORT_DECL {
            report_import(node, cx, out);
            return;
        }
        if node
            .ancestors()
            .any(|a| matches!(a.kind(), SyntaxKind::IMPORT_DECL | SyntaxKind::ERROR))
            || (node.kind() != SyntaxKind::ANNOTATION
                && node
                    .ancestors()
                    .any(|a| a.kind() == SyntaxKind::PACKAGE_DECL))
            || vlie_analysis_declarations_java::in_unread_permits_clause(node, cx)
        {
            return;
        }
        let header_of = class_header_of(node);
        let (name_part, segments) = name_segments(node);
        // Each name of a qualified name that selects a class is checked, the
        // qualifier's classes included, as `Attr.visitSelect` checks each
        // class it selects: `Helper.Inner` reports `Helper`.
        for (idx, last) in segments.iter().enumerate() {
            let type_ref = prefix_type_ref(&segments, idx, last);
            let Some(tid) = cx.resolve_type_ref_at(node, &type_ref) else {
                continue;
            };
            let Some(declared_in) = vlie_declaration_index::auxiliary_class_file(cx.db(), tid)
            else {
                continue;
            };
            if cx.declares(declared_in) {
                continue;
            }
            // The class name a class header names is checked before the
            // auxiliary class may be marked, unless a class this file
            // completes earlier named it (ADR-0580).
            if let Some(decl) = &header_of
                && !from_another_compilation(cx, declared_in)
                && !named_by_an_earlier_class(cx, decl, tid)
            {
                continue;
            }
            // A qualified name, `p.Helper`, is a selection javac reports at
            // its `.`, so the range is the `.` and the selected name
            // (ADR-0531).
            let dot = name_part.iter().filter_map(|e| e.as_token()).rfind(|t| {
                t.kind() == SyntaxKind::DOT && t.text_range().end() <= last.text_range().start()
            });
            let range = dot.map_or(last.text_range(), |dot| {
                rowan::TextRange::new(dot.text_range().start(), last.text_range().end())
            });
            out.push(Diagnostic::with_args(
                DiagnosticKind::AuxiliaryClassUse,
                range,
                [
                    SmolStr::new(last.text()),
                    declaring_file_name(cx, declared_in),
                ],
            ));
        }
    }
}

/// J04007 for each auxiliary class an import's name selects, `Helper` in
/// `import p.Helper.Inner;`, `import p.Helper;` or `import p.Helper.*;`,
/// when another compilation declares the class.
///
/// javac attributes an import's name in `TypeEnter.ImportsPhase`, before
/// any header of the file's classes. A class read from a class file is
/// marked auxiliary as soon as `ClassReader` reads its `SourceFile`
/// attribute, so an import of one from another compilation always warns. A
/// class of the same compilation is marked only once its header completes,
/// which happens before the import only when the compilation's order puts
/// its file, or a file whose classes name it, first; no order is known, so
/// that import is left out, as a class header's name is (ADR-0580).
fn report_import(node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
    let tokens: Vec<vlie_parse_queries::SyntaxToken> = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::DOT))
        .collect();
    let segments: Vec<&vlie_parse_queries::SyntaxToken> = tokens
        .iter()
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .collect();
    // An import's name is fully qualified, so its first name is a package
    // and no class.
    for (idx, last) in segments.iter().enumerate().skip(1) {
        let type_ref = vlie_item_tree::TypeRef::named(
            segments[..idx]
                .iter()
                .map(|t| vlie_item_tree::Name::new(t.text()))
                .collect::<Vec<_>>(),
            vlie_item_tree::Name::new(last.text()),
        );
        let Some(tid) = cx.resolve_type_ref_at(node, &type_ref) else {
            continue;
        };
        let Some(declared_in) = vlie_declaration_index::auxiliary_class_file(cx.db(), tid) else {
            continue;
        };
        if !from_another_compilation(cx, declared_in) {
            continue;
        }
        let dot = tokens.iter().rfind(|t| {
            t.kind() == SyntaxKind::DOT && t.text_range().end() <= last.text_range().start()
        });
        let range = dot.map_or(last.text_range(), |dot| {
            rowan::TextRange::new(dot.text_range().start(), last.text_range().end())
        });
        out.push(Diagnostic::with_args(
            DiagnosticKind::AuxiliaryClassUse,
            range,
            [
                SmolStr::new(last.text()),
                declaring_file_name(cx, declared_in),
            ],
        ));
    }
}

/// Whether `declared_in` belongs to a compilation other than the file
/// under analysis, so javac reads its classes from class files and marks an
/// auxiliary one before any use: another compilation, or, where the files
/// have none, another build module, which each compile on their own. An
/// unknown compilation or module is never another.
fn from_another_compilation(cx: &SemanticContext<'_>, declared_in: vlie_core::FileId) -> bool {
    let db = cx.db();
    let own = cx.file().file_id(db);
    let compilations = db
        .file_compilations()
        .map(|c| (c.compilation_of(db, own), c.compilation_of(db, declared_in)));
    if let Some((Some(own), Some(theirs))) = compilations {
        return own != theirs;
    }
    let modules = db
        .module_assignments()
        .map(|a| (a.module_of(db, own), a.module_of(db, declared_in)));
    matches!(modules, Some((Some(own), Some(theirs))) if own != theirs)
}

const TYPE_DECLS: &[SyntaxKind] = &[
    SyntaxKind::CLASS_DECL,
    SyntaxKind::INTERFACE_DECL,
    SyntaxKind::ENUM_DECL,
    SyntaxKind::RECORD_DECL,
    SyntaxKind::ANNOTATION_DECL,
];

/// The class whose hierarchy `node` names, when `node` is an annotation of
/// the declaration of a class that isn't local, or a class it names in its
/// `extends` or `implements` clause, type arguments left out.
///
/// javac checks these names while `TypeEnter.HierarchyPhase` completes the
/// class (`markDeprecated`, `attribSuperTypes`), and a class is marked
/// auxiliary only once `TypeEnter.HeaderPhase` completes it, which for a
/// class first named there comes later in the same round. A name is
/// therefore reported only when a round before this class's already
/// completed the named class's header, which depends on the order of the
/// compilation's files, chosen by the build tool (ADR-0580).
fn class_header_of(node: &SyntaxNode) -> Option<SyntaxNode> {
    let parent = node.parent()?;
    let decl = match (node.kind(), parent.kind()) {
        (SyntaxKind::ANNOTATION, SyntaxKind::MODIFIER_LIST) => parent.parent()?,
        (
            SyntaxKind::CLASS_TYPE,
            SyntaxKind::SUPER_CLASS | SyntaxKind::EXTENDS_LIST | SyntaxKind::IMPLEMENTS_LIST,
        ) => parent.parent()?,
        _ => return None,
    };
    (TYPE_DECLS.contains(&decl.kind()) && !is_local(&decl)).then_some(decl)
}

/// Whether a class of this file that javac completes in a round before
/// `decl`'s names `target` in its header or the signatures of its members,
/// which completes `target` through its header in that round.
///
/// `Enter.complete` completes the classes in the order it entered them, a
/// class before the classes nested in it, and a round completes the class
/// with every class its hierarchy names; a class before `decl` that names
/// `decl` there pulls `decl` into its own round, so nothing is certain then.
fn named_by_an_earlier_class<'db>(
    cx: &SemanticContext<'db>,
    decl: &SyntaxNode,
    target: vlie_salsa::TypeId<'db>,
) -> bool {
    let root = decl.ancestors().last().unwrap_or_else(|| decl.clone());
    let start = decl.text_range().start();
    let earlier: Vec<SyntaxNode> = root
        .descendants()
        .filter(|d| TYPE_DECLS.contains(&d.kind()) && !is_local(d))
        .take_while(|d| d.text_range().start() < start)
        .collect();
    let permits_parsed = vlie_analysis_declarations_java::permits_clause_parsed(cx);
    let named_by = |class: &SyntaxNode| -> Vec<vlie_salsa::TypeId<'db>> {
        let mut resolved = Vec::new();
        for d in signature_names(class, permits_parsed) {
            let (_, segments) = name_segments(&d);
            for (idx, last) in segments.iter().enumerate() {
                if let Some(tid) =
                    cx.resolve_type_ref_at(&d, &prefix_type_ref(&segments, idx, last))
                {
                    resolved.push(tid);
                }
            }
        }
        resolved
    };
    let names: Vec<Vec<vlie_salsa::TypeId<'db>>> = earlier.iter().map(named_by).collect();
    let this = vlie_analysis_semantic_context::semantic::common::declared_class(cx, decl);
    if this.is_some_and(|this| names.iter().flatten().any(|&t| t == this)) {
        return false;
    }
    names.iter().flatten().any(|&t| t == target)
}

/// The class types and annotations a class's header and its members'
/// signatures name: the names `TypeEnter` attributes while it completes the
/// class, before any body or initializer, and before any class nested in it.
fn signature_names(class: &SyntaxNode, permits_parsed: bool) -> Vec<SyntaxNode> {
    class
        .descendants()
        .filter(|d| matches!(d.kind(), SyntaxKind::CLASS_TYPE | SyntaxKind::ANNOTATION))
        .filter(|d| {
            d.ancestors().skip(1).take_while(|a| a != class).all(|a| {
                matches!(
                    a.kind(),
                    SyntaxKind::MODIFIER_LIST
                        | SyntaxKind::SUPER_CLASS
                        | SyntaxKind::EXTENDS_LIST
                        | SyntaxKind::IMPLEMENTS_LIST
                        | SyntaxKind::TYPE_PARAM_LIST
                        | SyntaxKind::TYPE_PARAM
                        | SyntaxKind::TYPE_BOUND
                        | SyntaxKind::TYPE_ARG_LIST
                        | SyntaxKind::WILDCARD_TYPE
                        | SyntaxKind::ARRAY_TYPE
                        | SyntaxKind::CLASS_TYPE
                        | SyntaxKind::CLASS_BODY
                        | SyntaxKind::ENUM_BODY
                        | SyntaxKind::FIELD_DECL
                        | SyntaxKind::METHOD_DECL
                        | SyntaxKind::CONSTRUCTOR_DECL
                        | SyntaxKind::PARAM_LIST
                        | SyntaxKind::PARAM
                        | SyntaxKind::THROWS_LIST
                        | SyntaxKind::RECORD_COMPONENT
                ) || (permits_parsed && a.kind() == SyntaxKind::PERMITS_LIST)
            })
        })
        .collect()
}

/// Whether a type declaration is local: a block, not a class body, holds it.
fn is_local(decl: &SyntaxNode) -> bool {
    decl.ancestors()
        .skip(1)
        .find(|a| {
            matches!(
                a.kind(),
                SyntaxKind::BLOCK
                    | SyntaxKind::CLASS_BODY
                    | SyntaxKind::ENUM_BODY
                    | SyntaxKind::SOURCE_FILE
            )
        })
        .is_some_and(|a| a.kind() == SyntaxKind::BLOCK)
}

/// The tokens and identifier segments of a type or annotation name before any
/// annotation argument list `(`.
fn name_segments(
    node: &SyntaxNode,
) -> (
    Vec<vlie_parse_queries::SyntaxElement>,
    Vec<vlie_parse_queries::SyntaxToken>,
) {
    // javac attributes an annotation's name as it does a type's
    // (`Attr.checkIdInternal`), the package declaration's annotations
    // included; the package's own name is no type. An annotation's name ends
    // at its arguments' `(`.
    let name_part: Vec<_> = node
        .children_with_tokens()
        .take_while(|e| e.kind() != SyntaxKind::L_PAREN)
        .collect();
    let segments: Vec<vlie_parse_queries::SyntaxToken> = name_part
        .iter()
        .filter_map(|e| e.as_node())
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .filter_map(|n| {
            n.children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
        })
        .collect();
    (name_part, segments)
}

fn prefix_type_ref(
    segments: &[vlie_parse_queries::SyntaxToken],
    idx: usize,
    last: &vlie_parse_queries::SyntaxToken,
) -> vlie_item_tree::TypeRef {
    vlie_item_tree::TypeRef::named(
        segments[..idx]
            .iter()
            .map(|t| vlie_item_tree::Name::new(t.text()))
            .collect::<Vec<_>>(),
        vlie_item_tree::Name::new(last.text()),
    )
}

/// The name of the file that declares an auxiliary class, `Y.java`.
fn declaring_file_name(cx: &SemanticContext<'_>, file: vlie_core::FileId) -> SmolStr {
    cx.db()
        .lookup_file(file)
        .and_then(|sf| {
            sf.path(cx.db())
                .rsplit(['/', '\\'])
                .next()
                .map(SmolStr::new)
        })
        .unwrap_or_default()
}
