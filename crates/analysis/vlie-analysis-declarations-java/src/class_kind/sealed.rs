// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sealed-hierarchy and enum-finalizer semantic checks (JLS 8.1.1.2, 8.1.6,
//! 8.9.2, 9.1.1.4, 9.1.4).

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::{clause_range, declaration_header};
use vlie_syntax_kind::SyntaxKind;

use crate::semantic::common::{
    class_item_of, declared_class, implied_permits_of, resolve_class_including_local, source_text,
};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor, TypeNameAt, type_name_at};

use super::{at_declaration_keyword, decl_name, is_finalizer, value_parameters};

/// J14015, J14027, J14037–J14041 — a `permits` clause on an unsealed type,
/// or an entry that is a type variable, duplicated, the sealed type itself,
/// outside the allowed package/module, or not a direct subtype.
pub struct InvalidPermitsClauseCheck;

impl SemanticCheck for InvalidPermitsClauseCheck {
    fn name(&self) -> &'static str {
        "InvalidPermitsClauseCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::PermitsClauseOnUnsealedType,
            DiagnosticKind::PermitsTypeVariable,
            DiagnosticKind::PermitsEntryDuplicated,
            DiagnosticKind::PermitsSelf,
            DiagnosticKind::PermitsNonSubtype,
            DiagnosticKind::PermittedSubtypeInOtherPackage,
            DiagnosticKind::PermittedSubtypeInOtherModule,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(InvalidPermitsClauseVisitor)
    }
}

struct InvalidPermitsClauseVisitor;

impl SemanticVisitor for InvalidPermitsClauseVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::PERMITS_LIST]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !crate::permits_clause_parsed(cx) {
            return;
        }
        let Some(owner_decl) = node.parent() else {
            return;
        };
        let Some(owner_name) = decl_name(&owner_decl) else {
            return;
        };
        let Some(owner_tid) = declared_class(cx, &owner_decl) else {
            return;
        };
        let Some(modifiers) = vlie_hir_queries::local_class_item(cx.db(), owner_tid)
            .map(|class| class.modifiers)
            .or_else(|| class_item_of(cx, owner_tid).map(|class| class.modifiers))
        else {
            return;
        };
        if !modifiers.is_sealed() {
            if node.children().any(|c| c.kind() == SyntaxKind::CLASS_TYPE) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::PermitsClauseOnUnsealedType,
                    clause_range(node),
                    [owner_name],
                ));
            }
            return;
        }
        let mut seen = rustc_hash::FxHashSet::default();
        for ty in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        {
            let permitted = vlie_item_tree::java_type_ref(&ty);
            let vlie_item_tree::TypeRef::Named {
                name, qualifier, ..
            } = permitted.unannotated()
            else {
                continue;
            };
            let pname = SmolStr::new(name.as_str());
            if qualifier.is_empty()
                && let TypeNameAt::TypeVar(var) =
                    type_name_at(cx.db(), &cx.import_map(), &ty, &pname)
            {
                if !crate::context::is_cut_off(&ty, &var) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::PermitsTypeVariable,
                        ty.text_range(),
                        [pname],
                    ));
                }
                continue;
            }
            let Some(ptid) = resolve_class_including_local(cx, &ty, &permitted) else {
                continue;
            };
            let duplicated = !seen.insert(ptid);
            // javac checks duplication, self-reference, and module/package
            // reachability in TypeEnter before checking direct subtyping in
            // Attr, and evaluates direct supertypes across source, local, and
            // bytecode classes alike (JLS 8.1.6, 9.1.4).
            let invalid = if duplicated {
                Some(DiagnosticKind::PermitsEntryDuplicated)
            } else if ptid == owner_tid {
                Some(DiagnosticKind::PermitsSelf)
            } else if let Some(kind) = permitted_elsewhere(cx, owner_tid, ptid) {
                Some(kind)
            } else if is_known_non_subtype(cx, owner_tid, ptid) {
                Some(DiagnosticKind::PermitsNonSubtype)
            } else {
                None
            };
            if let Some(kind) = invalid {
                out.push(Diagnostic::with_args(kind, ty.text_range(), [pname]));
            }
        }
    }
}

/// Whether `ptid` is a resolved declaration that does not directly extend or
/// implement `owner_tid`.
fn is_known_non_subtype<'db>(
    cx: &SemanticContext<'db>,
    owner_tid: vlie_salsa::TypeId<'db>,
    ptid: vlie_salsa::TypeId<'db>,
) -> bool {
    let db = cx.db();
    match ptid.origin(db) {
        vlie_salsa::DeclOrigin::Error => false,
        vlie_salsa::DeclOrigin::Bytecode
            if cx.type_decl(ptid).kind(db) == vlie_declaration_types::DeclKind::Error =>
        {
            false
        }
        _ => !vlie_inference_bodies::direct_supertypes(db, cx.view(), ptid).contains(&owner_tid),
    }
}

/// Where a permitted subtype `permitted` lies that a sealed type `sealed`
/// can't reach (JLS 8.1.6): in another named module, or, both being in the
/// unnamed module, in another package. `None` when it is reachable, or when
/// either type's module isn't known, as a class file's isn't.
fn permitted_elsewhere(
    cx: &SemanticContext<'_>,
    sealed: vlie_salsa::TypeId<'_>,
    permitted: vlie_salsa::TypeId<'_>,
) -> Option<DiagnosticKind> {
    let db = cx.db();
    let file_of = |tid: vlie_salsa::TypeId<'_>| match tid.origin(db) {
        vlie_salsa::DeclOrigin::Source(file) => db.lookup_file(file),
        _ => None,
    };
    let (sealed_file, permitted_file) = (file_of(sealed)?, file_of(permitted)?);
    let graph = crate::module_graph::module_graph(db);
    let named_module = |sf: vlie_salsa::SourceFile| -> Option<SmolStr> {
        if let Some(vlie_salsa::ModulePlacement::Patch { name }) = db
            .module_placements()
            .and_then(|p| p.by_file(db).get(&sf.file_id(db)))
        {
            return Some(name.clone());
        }
        graph
            .owning_module_index(db, sf)
            .map(|idx| graph.modules[idx].name.clone())
    };
    match (named_module(sealed_file), named_module(permitted_file)) {
        (Some(a), Some(b)) if a != b => Some(DiagnosticKind::PermittedSubtypeInOtherModule),
        (None, None) if sealed.fqn(db).package != permitted.fqn(db).package => {
            Some(DiagnosticKind::PermittedSubtypeInOtherPackage)
        }
        _ => None,
    }
}

/// The structural sealed rules of JLS 8.1.1.2 and 9.1.1.4, read from the
/// permitted list: a sealed type must permit a subtype (J14017), and a class
/// or interface it permits must close the hierarchy again as `final`,
/// `sealed` or `non-sealed` (J14018), a record or enum being implicitly
/// final and an interface never final.
pub struct SealedStructureCheck;

impl SemanticCheck for SealedStructureCheck {
    fn name(&self) -> &'static str {
        "SealedStructureCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::SealedTypeWithoutSubtypes,
            DiagnosticKind::PermittedSubtypeNotClosed,
            DiagnosticKind::NonSealedWithoutSealedSupertype,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SealedStructureVisitor)
    }
}

struct SealedStructureVisitor;

impl SemanticVisitor for SealedStructureVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL, SyntaxKind::INTERFACE_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(cname) = decl_name(node) else {
            return;
        };
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(cls) = class_item_of(cx, tid) else {
            return;
        };
        let header = declaration_header(node);
        let from = cx.file().file_id(cx.db());
        let declares_permits = node
            .children()
            .any(|c| c.kind() == SyntaxKind::PERMITS_LIST);
        let permits_nothing = if crate::permits_clause_parsed(cx) {
            !declares_permits
                && vlie_name_resolution::permitted_subtypes(cx.db(), tid, from)
                    .is_some_and(|permitted| permitted.is_empty())
        } else {
            cls.modifiers.is_sealed() && implied_permits_of(cx, tid).is_empty()
        };
        if permits_nothing {
            out.push(at_declaration_keyword(
                Diagnostic::with_args(
                    DiagnosticKind::SealedTypeWithoutSubtypes,
                    header,
                    [SmolStr::new(cname.as_str())],
                ),
                node,
            ));
        }
        if cls
            .modifiers
            .contains(vlie_item_tree::Modifiers::NON_SEALED)
        {
            let supers: Vec<Option<vlie_salsa::TypeId<'_>>> = cls
                .superclass
                .iter()
                .chain(cls.interfaces.iter())
                .map(|sref| vlie_name_resolution::resolve_supertype_ref(cx.db(), tid, sref))
                .collect();
            let none_sealed = supers.iter().all(|s| {
                s.is_some_and(|sid| {
                    vlie_name_resolution::permitted_subtypes(cx.db(), sid, from).is_none()
                })
            });
            if none_sealed {
                out.push(at_declaration_keyword(
                    Diagnostic::with_args(
                        DiagnosticKind::NonSealedWithoutSealedSupertype,
                        header,
                        [SmolStr::new(cname.as_str())],
                    ),
                    node,
                ));
            }
        }
        let closed = cls.modifiers.contains(vlie_item_tree::Modifiers::SEALED)
            || cls
                .modifiers
                .contains(vlie_item_tree::Modifiers::NON_SEALED)
            || (node.kind() == SyntaxKind::CLASS_DECL
                && cls.modifiers.contains(vlie_item_tree::Modifiers::FINAL));
        if closed {
            return;
        }
        let extends_permitting_sealed = cls
            .superclass
            .iter()
            .chain(cls.interfaces.iter())
            .filter_map(|sref| vlie_name_resolution::resolve_supertype_ref(cx.db(), tid, sref))
            .any(|sid| {
                vlie_name_resolution::permitted_subtypes(cx.db(), sid, from)
                    .is_some_and(|permitted| permitted.contains(&tid))
            });
        if extends_permitting_sealed {
            out.push(at_declaration_keyword(
                Diagnostic::with_args(
                    DiagnosticKind::PermittedSubtypeNotClosed,
                    header,
                    [SmolStr::new(cname.as_str())],
                ),
                node,
            ));
        }
    }
}

/// The direct superclass or interfaces named in a type declaration's header.
fn written_supertypes(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> + '_ {
    node.children()
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::SUPER_CLASS | SyntaxKind::EXTENDS_LIST | SyntaxKind::IMPLEMENTS_LIST
            )
        })
        .flat_map(|clause| clause.children())
        .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
}

/// Resolve a superclass or interface in its written header or creation
/// scope, including declarations local to a body.
fn sealed_supertype<'db>(
    cx: &SemanticContext<'db>,
    ty: &SyntaxNode,
) -> Option<(vlie_salsa::TypeId<'db>, Vec<vlie_salsa::TypeId<'db>>)> {
    let written = vlie_item_tree::java_type_ref(ty);
    let sid = resolve_class_including_local(cx, ty, &written)?;
    let from = cx.file().file_id(cx.db());
    let permitted = vlie_name_resolution::permitted_subtypes(cx.db(), sid, from).or_else(|| {
        vlie_hir_queries::local_class_item(cx.db(), sid)
            .filter(|item| item.is_implicitly_sealed_enum())
            .map(|_| Vec::new())
    })?;
    Some((sid, permitted))
}

/// A directly or indirectly local class, record or interface uses javac's
/// dedicated diagnostic (`isDirectlyOrIndirectlyLocal`) for a sealed
/// supertype. Enums use the ordinary permitted-subtype check.
fn local_sealed_rule(node: &SyntaxNode) -> bool {
    node.kind() != SyntaxKind::ENUM_DECL
        && node.ancestors().skip(1).any(|a| {
            matches!(
                a.kind(),
                SyntaxKind::BLOCK | SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT
            )
        })
}

/// J14022 for an enum's own `finalize()` (JLS 8.9.2), and J14024 for a local
/// or anonymous class whose direct supertype is sealed (JLS 8.1.1.2, 15.9.5).
/// A supertype that doesn't resolve reports nothing.
pub struct LocalAndEnumClassRulesCheck;

impl SemanticCheck for LocalAndEnumClassRulesCheck {
    fn name(&self) -> &'static str {
        "LocalAndEnumClassRulesCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::EnumDeclaresFinalize,
            DiagnosticKind::LocalClassExtendsSealed,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(LocalAndEnumClassRulesVisitor)
    }
}

struct LocalAndEnumClassRulesVisitor;

impl SemanticVisitor for LocalAndEnumClassRulesVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::ENUM_DECL,
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::NEW_EXPR,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::ENUM_DECL {
            enum_finalize(node, out);
            return;
        }
        let (supertypes, at): (Vec<SyntaxNode>, rowan::TextRange) = match node.kind() {
            SyntaxKind::NEW_EXPR => {
                let Some(body) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_BODY)
                else {
                    return;
                };
                let supertypes = node
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                    .take(1)
                    .collect();
                (supertypes, body.text_range())
            }
            _ if local_sealed_rule(node) => {
                (written_supertypes(node).collect(), declaration_header(node))
            }
            _ => return,
        };
        for ty in supertypes {
            let Some((sid, _)) = sealed_supertype(cx, &ty) else {
                continue;
            };
            let sname = sid
                .fqn(cx.db())
                .class_path
                .last()
                .cloned()
                .unwrap_or_default();
            let diagnostic =
                Diagnostic::with_args(DiagnosticKind::LocalClassExtendsSealed, at, [sname]);
            out.push(if node.kind() == SyntaxKind::NEW_EXPR {
                diagnostic
            } else {
                at_declaration_keyword(diagnostic, node)
            });
            break;
        }
    }
}

/// J14022 for a `finalize()` declared in `enum_decl`'s own body.
fn enum_finalize(enum_decl: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let methods = enum_decl
        .children()
        .filter(|c| matches!(c.kind(), SyntaxKind::ENUM_BODY | SyntaxKind::CLASS_BODY))
        .flat_map(|b| b.children())
        .filter(|m| m.kind() == SyntaxKind::METHOD_DECL);
    for method in methods {
        let Some(name) = method.children().find(|c| c.kind() == SyntaxKind::NAME) else {
            continue;
        };
        let no_params = value_parameters(&method).next().is_none();
        if is_finalizer(&source_text(&name), no_params) {
            out.push(Diagnostic::new(
                DiagnosticKind::EnumDeclaresFinalize,
                name.text_range(),
            ));
        }
    }
}

/// J14016 — a class whose `extends`/`implements` reaches a `sealed` supertype
/// that does not list it in its `permits` clause.
pub struct IllegalSealedSubtypeCheck;

impl SemanticCheck for IllegalSealedSubtypeCheck {
    fn name(&self) -> &'static str {
        "IllegalSealedSubtypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::IllegalSealedSubtype]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(IllegalSealedSubtypeVisitor)
    }
}

struct IllegalSealedSubtypeVisitor;

impl SemanticVisitor for IllegalSealedSubtypeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if local_sealed_rule(node) {
            return;
        }
        let Some(cname) = decl_name(node) else {
            return;
        };
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let header = declaration_header(node);
        for ty in written_supertypes(node) {
            let Some((sid, permitted)) = sealed_supertype(cx, &ty) else {
                continue;
            };
            if !permitted.contains(&tid) {
                let sname = sid
                    .fqn(cx.db())
                    .class_path
                    .last()
                    .cloned()
                    .unwrap_or_else(|| SmolStr::new("<sealed>"));
                out.push(at_declaration_keyword(
                    Diagnostic::with_args(
                        DiagnosticKind::IllegalSealedSubtype,
                        header,
                        [SmolStr::new(cname.as_str()), sname],
                    ),
                    node,
                ));
                break;
            }
        }
    }
}
