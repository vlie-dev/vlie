// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What one file's analysis answers, as text.

use std::collections::BTreeSet;

use vlie_common::{FileId, Language};
use vlie_hir::{BindingId, Expr, FunctionLoc, ItemLoc};
use vlie_resolve::{CompletionCandidateKind, Namespace, ResolvedName};
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};

use super::Observed;
use super::render::{observe_inference, render_origin};
use crate::all_diagnostics;

fn path(db: &dyn Db, file: FileId) -> String {
    db.lookup_file(file)
        .expect("fixture file")
        .path(db)
        .to_string()
}

fn address<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> String {
    format!(
        "{} {:?} {:?} {:?}",
        path(db, func.file(db)),
        func.item_loc(db),
        func.owner(db),
        func.inner(db)
    )
}

fn binding_site<'db>(db: &'db dyn Db, owner: FunctionLoc<'db>, id: BindingId<'db>) -> String {
    let body = vlie_hir::function_body(db, owner);
    let site = body
        .source_map
        .binding_name_range_at(id, vlie_hir::body_base_offset(db, owner))
        .unwrap_or_else(|| {
            body.source_map
                .binding_range_at(id, vlie_hir::body_base_offset(db, owner))
        });
    format!(
        "{}@{site:?} in {}",
        body.body.bindings[id].name,
        address(db, owner)
    )
}

fn type_name<'db>(db: &'db dyn Db, ty: TypeId<'db>) -> String {
    let fqn = ty.fqn(db);
    format!(
        "{}.{} in {}",
        fqn.package,
        fqn.class_path.join("."),
        render_origin(db, &ty.origin(db))
    )
}

/// Compare declaration sites and owners across databases, avoiding Salsa
/// handles and binding indices whose identities are local to a single arena.
fn describe<'db>(db: &'db dyn Db, func: FunctionLoc<'db>, resolved: &ResolvedName<'db>) -> String {
    match *resolved {
        ResolvedName::Local(id) => format!("local {}", binding_site(db, func, id)),
        ResolvedName::Captured { owner, binding } => {
            format!("capture {}", binding_site(db, owner, binding))
        }
        ResolvedName::Member {
            owner,
            member_index,
        } => format!("member {}#{member_index}", type_name(db, owner)),
        ResolvedName::Extension {
            receiver,
            member_index,
        } => format!("extension {}#{member_index}", type_name(db, receiver)),
        ResolvedName::Type(t) => format!("type {}", type_name(db, t)),
        ResolvedName::TopLevelFn { file, item_index } => {
            format!("fn {}#{item_index}", path(db, file))
        }
        ResolvedName::ScriptProperty { file, item_index } => {
            format!("script property {}#{item_index}", path(db, file))
        }
        ResolvedName::Package(ref package) => format!("package {package:?}"),
        ResolvedName::Error => "error".into(),
    }
}

/// A correct list of spellings can still point completion at a stale declaration.
fn candidate_site<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    candidate: &CompletionCandidateKind<'db>,
) -> String {
    use CompletionCandidateKind as Kind;
    let target = match *candidate {
        Kind::Local(binding) => ResolvedName::Local(binding),
        Kind::Captured { owner, binding } => ResolvedName::Captured { owner, binding },
        Kind::Member {
            owner,
            member_index,
        } => ResolvedName::Member {
            owner,
            member_index,
        },
        Kind::Extension {
            receiver,
            member_index,
        } => ResolvedName::Extension {
            receiver,
            member_index,
        },
        Kind::Type(t) => ResolvedName::Type(t),
        Kind::Package(ref package) => ResolvedName::Package(package.clone()),
        Kind::TopLevel { file, item_index } => {
            return format!("item {}#{item_index}", path(db, file));
        }
    };
    describe(db, func, &target)
}

fn add_initializers<'db>(
    db: &'db dyn Db,
    file: FileId,
    class: &vlie_def::ClassItem,
    loc: &ItemLoc,
    owners: &mut Vec<FunctionLoc<'db>>,
) {
    owners.push(FunctionLoc::class_init(db, file, loc.clone()));
    for (i, member) in class.members.iter().enumerate() {
        if let vlie_def::MemberItem::Nested(nested) = member {
            add_initializers(db, file, nested, &loc.clone().nested(i as u32), owners);
        }
    }
}

/// Observe both populated and empty answers. A miss at a use can turn into a
/// hit even if the use itself survives the edit unchanged.
fn observe_names<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    func: FunctionLoc<'db>,
    out: &mut Vec<String>,
) {
    let body = vlie_hir::function_body(db, func);
    let map = vlie_resolve::file_import_map(db, sf);
    let render = |answers: &[ResolvedName<'db>]| {
        answers
            .iter()
            .map(|r| describe(db, func, r))
            .collect::<Vec<_>>()
            .join(",")
    };
    for (scope, _) in body.scopes.iter() {
        out.push(format!("scope {} {scope:?}", address(db, func)));
        let mut uses = BTreeSet::new();
        for (id, expr) in body.body.exprs.iter() {
            if body
                .scopes
                .expr_scopes
                .get(&id)
                .copied()
                .unwrap_or(body.scopes.root)
                != scope
            {
                continue;
            }
            match expr {
                Expr::Path(p) => uses.extend(p.segments.first().cloned()),
                Expr::Call {
                    receiver: None,
                    method_name,
                    ..
                } => {
                    uses.insert(method_name.clone());
                    let calls = vlie_resolve::resolve_callee_in_body(
                        db,
                        &map,
                        func,
                        &body,
                        scope,
                        method_name,
                        &vlie_infer::InferredFacts,
                    );
                    out.push(format!("call {method_name} {}", render(&calls)));
                }
                _ => {}
            }
        }
        for ns in [Namespace::Value, Namespace::Type, Namespace::Both] {
            let mut names = uses.clone();
            for candidate in vlie_resolve::visible_names_at(
                db,
                func,
                scope,
                ns,
                None,
                &vlie_infer::InferredFacts,
            ) {
                let site = candidate_site(db, func, &candidate.kind);
                out.push(format!("visible {ns:?} {} {site}", candidate.name));
                names.insert(candidate.name);
            }
            for name in names {
                let targets = vlie_resolve::resolve_name_in_body(
                    db,
                    &map,
                    func,
                    &body,
                    scope,
                    &name,
                    ns,
                    &vlie_infer::InferredFacts,
                );
                let any = vlie_resolve::resolve_name_in_body_any(
                    db,
                    &map,
                    func,
                    &body,
                    scope,
                    &name,
                    ns,
                    &vlie_infer::InferredFacts,
                );
                out.push(format!(
                    "lookup {ns:?} {name} {} / {}",
                    render(&targets),
                    render(&any)
                ));
            }
        }
    }
}

/// Observe the analysis of `sf` at several layers, not just the top.
///
/// `all_diagnostics` alone is too coarse an observable: a stale memo can be
/// wrong without changing any reported diagnostic for a given input, as a
/// falsely backdated `TypeDecl` does while `parameterized_supertypes` shows
/// it. So the observable holds the diagnostics, the names every function and
/// Kotlin class initialization scope sees, the supertype chains on which
/// member resolution depends, and the inference of every function.
pub(super) fn observe(db: &TestDb, sf: SourceFile) -> Observed {
    let diagnostics = all_diagnostics(db.db(), sf);
    let mut out = Vec::new();
    let tree = vlie_def::queries::item_tree(db.db(), sf);
    let mut owners = vlie_hir::file_functions(db.db(), sf);
    if sf.language(db.db()) != Language::Java {
        for (i, item) in tree.items.iter().enumerate() {
            if let vlie_def::Item::Class(class) = item {
                add_initializers(
                    db.db(),
                    sf.file_id(db.db()),
                    class,
                    &ItemLoc::top_level(i as u32),
                    &mut owners,
                );
            }
        }
    }
    for owner in owners {
        observe_names(db.db(), sf, owner, &mut out);
    }

    let package = tree.package.as_ref().map_or_else(String::new, |p| {
        let segments: Vec<&str> = p.segments().iter().map(|s| s.as_str()).collect();
        segments.join(".")
    });
    for item in tree.items.iter() {
        let vlie_def::Item::Class(class) = item else {
            continue;
        };
        let Some(name) = class.name.as_ref() else {
            continue;
        };
        if let Some(tid) = vlie_def::resolve_type_id(db.db(), &package, name.as_str()) {
            observe_supertypes(db.db(), class, tid, &mut out);
        }
    }
    observe_inference(db, sf, &mut out);
    Observed {
        text: sf.content(db.db()).to_string(),
        diagnostics,
        queries: out,
    }
}

/// The supertype chain of `class`, declared as `tid`, and of its member types.
/// This is the layer a backdating defect corrupts while many inputs report the
/// same diagnostics.
fn observe_supertypes<'db>(
    db: &'db dyn Db,
    class: &vlie_def::ClassItem,
    tid: TypeId<'db>,
    out: &mut Vec<String>,
) {
    let ty = vlie_types::Type::new(
        db,
        vlie_types::TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        vlie_types::Nullability::NotNull,
    );
    let chain: Vec<String> =
        vlie_infer::parameterized_supertypes(db, vlie_def::ClassViewKey::POOL, ty)
            .iter()
            .map(|s| match s.kind(db) {
                vlie_types::TypeKind::Applied { base, .. } => format!(
                    "{}@{}",
                    base.fqn(db).class_path.join("."),
                    render_origin(db, &base.origin(db))
                ),
                other => format!("{other:?}"),
            })
            .collect();
    out.push(format!(
        "supers {}: {}",
        type_name(db, tid),
        chain.join(",")
    ));
    for member in class.members.iter() {
        let vlie_def::MemberItem::Nested(nested) = member else {
            continue;
        };
        let Some(name) = nested.name.as_ref() else {
            continue;
        };
        if let Some(tid) = vlie_def::declared_nested_type_id(db, tid, name.as_str()) {
            observe_supertypes(db, nested, tid, out);
        }
    }
}
