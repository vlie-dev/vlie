// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J13023 `InheritedNameClash`, J13024 `InheritedMethodsNameClash` and J13030
//! `InheritedStaticNameClash`: a
//! method a class declares whose signature, read as a member of the class,
//! makes two methods of one erasure members that neither overrides the
//! other (JLS 8.4.8.3).
//!
//! Each method `m` the class declares is checked against every method of
//! its name the class's closure has as a member, all read as members of the
//! class, so a supertype's type variables take the arguments the class gives
//! them (JLS 8.4.8). For an instance method, each method `m1` that `m`
//! overrides, `m` itself included, is set against every other method `m2`:
//! when `m`'s signature isn't a subsignature of `m2`'s (JLS 8.4.2) and `m1`
//! and `m2` have the same erasure as declared, the two clash. `m1` being `m`
//! is J13023, javac's `name.clash.same.erasure.no.override`; `m1` being an
//! inherited method is J13024, its `name.clash.same.erasure.no.override.1`.
//! A static method is set against every static member it doesn't hide by
//! subsignature, J13030 with javac's `name.clash.same.erasure.no.hide`.
//! Method variables are compared by position. A missing type leaves
//! unrelated overloads and mismatches in other positions checkable.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::InheritedMethod;
use vlie_item_tree::{FunctionItem, MemberItem, Modifiers};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::{class_item_of, declared_class};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J13023, J13024 and J13030, as the module describes them.
pub struct InheritedNameClashCheck;

impl SemanticCheck for InheritedNameClashCheck {
    fn name(&self) -> &'static str {
        "InheritedNameClashCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::InheritedNameClash,
            DiagnosticKind::InheritedMethodsNameClash,
            DiagnosticKind::InheritedStaticNameClash,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(InheritedNameClashVisitor)
    }
}

struct InheritedNameClashVisitor;

impl SemanticVisitor for InheritedNameClashVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL, SyntaxKind::INTERFACE_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(cls) = class_item_of(cx, tid) else {
            return;
        };
        let cst_methods: Vec<SyntaxNode> = node
            .children()
            .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
            .into_iter()
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
            .collect();
        let own = cls.members.iter().enumerate().filter_map(|(i, m)| match m {
            MemberItem::Method(method) => Some((i as u32, method)),
            _ => None,
        });
        if cst_methods.is_empty() || cst_methods.len() != own.clone().count() {
            return;
        }
        let closure = vlie_inference_bodies::inherited_method_closure(cx.db(), cx.view(), tid);
        let mut inherited = FxHashMap::default();
        for method in closure.methods.iter().filter(|d| d.owner != tid) {
            inherited
                .entry((&method.name, method.is_static))
                .or_insert_with(Vec::new)
                .push(method);
        }
        let fim = cx.import_map();
        for (cst, (index, member)) in cst_methods.iter().zip(own) {
            let key = (&member.name, member.modifiers.contains(Modifiers::STATIC));
            if let Some(candidates) = inherited.get(&key)
                && let Some(diagnostic) = clash(cx, tid, &fim, candidates, index, member, cst)
            {
                out.push(diagnostic);
            }
        }
    }
}

/// The clash the method at `index` of `class` makes, if any.
fn clash<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    candidates: &[&InheritedMethod<'db>],
    index: u32,
    member: &FunctionItem,
    cst: &SyntaxNode,
) -> Option<Diagnostic> {
    let db = cx.db();
    let sym = vlie_inference_bodies::clash_parameters(db, fim, class, class, index)?;
    let is_static = member.modifiers.contains(Modifiers::STATIC);
    let name = &member.name;
    let at = cst
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)?
        .text_range();
    let owner_name =
        |owner: TypeId<'db>| owner.fqn(db).class_path.last().cloned().unwrap_or_default();
    let own = vlie_inference_bodies::erased_parameter_names(db, cx.view(), class, class, index)?;
    let mut overridden = Vec::new();
    let mut unrelated = FxHashMap::default();
    for &d in candidates {
        let Some(params) =
            vlie_inference_bodies::clash_parameters(db, fim, class, d.owner, d.index)
        else {
            continue;
        };
        let Some(matches) = sym.subsignature(db, class, &params) else {
            continue;
        };
        let Some(erased) =
            vlie_inference_bodies::erased_parameter_names(db, cx.view(), d.owner, d.owner, d.index)
        else {
            continue;
        };
        if matches {
            overridden.push((d.owner, erased));
        } else if own == erased {
            let kind = if is_static {
                DiagnosticKind::InheritedStaticNameClash
            } else {
                DiagnosticKind::InheritedNameClash
            };
            return Some(Diagnostic::with_args(
                kind,
                at,
                [SmolStr::new(name.as_str()), owner_name(d.owner)],
            ));
        } else {
            unrelated.entry(erased).or_insert(d.owner);
        }
    }
    if !is_static {
        for (first, erased) in overridden {
            if let Some(&other) = unrelated.get(&erased) {
                return Some(Diagnostic::with_args(
                    DiagnosticKind::InheritedMethodsNameClash,
                    at,
                    [
                        SmolStr::new(name.as_str()),
                        owner_name(first),
                        owner_name(other),
                    ],
                ));
            }
        }
    }
    None
}
