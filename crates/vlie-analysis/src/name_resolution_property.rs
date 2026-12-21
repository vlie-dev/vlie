// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incremental analysis must agree with a fresh database on the edited
//! source. Check intermediate queries too. A change to a type's superclass
//! can leave the diagnostics unchanged even when a stale memo still names
//! the old superclass.

use std::collections::BTreeSet;
use std::sync::Arc;

use salsa::Setter as _;
use vlie_common::{ContentHash, FileId, Language};
use vlie_hir::{BindingId, Expr, FunctionLoc, ItemLoc};
use vlie_resolve::{CompletionCandidateKind, Namespace, ResolvedName, WrittenSupertypes};
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};

use super::all_diagnostics;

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
        .binding_name_range(id)
        .unwrap_or_else(|| body.source_map.binding_range(id));
    format!(
        "{}@{site:?} in {}",
        body.body.bindings[id].name,
        address(db, owner)
    )
}

fn type_name<'db>(db: &'db dyn Db, ty: TypeId<'db>) -> String {
    let fqn = ty.fqn(db);
    let file = match ty.origin(db) {
        vlie_salsa::DeclOrigin::Source(file) => path(db, file),
        origin => format!("{origin:?}"),
    };
    format!("{}.{} in {file}", fqn.package, fqn.class_path.join("."))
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
    for (scope, _) in body.scopes.scopes.iter() {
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
                        &WrittenSupertypes,
                    );
                    out.push(format!("call {method_name} {}", render(&calls)));
                }
                _ => {}
            }
        }
        for ns in [Namespace::Value, Namespace::Type, Namespace::Both] {
            let mut names = uses.clone();
            for candidate in vlie_resolve::visible_names_at(db, func, scope, ns, None) {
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
                    &WrittenSupertypes,
                );
                let any = vlie_resolve::resolve_name_in_body_any(
                    db,
                    &map,
                    func,
                    &body,
                    scope,
                    &name,
                    ns,
                    &WrittenSupertypes,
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

/// Observe diagnostics, every function and Kotlin class initialization
/// scope, and the supertype chains on which member resolution depends.
fn observe(db: &TestDb, sf: SourceFile) -> Vec<String> {
    let mut out: Vec<String> = all_diagnostics(db.db(), sf)
        .iter()
        .map(|d| format!("diag {:?}@{:?}:{}", d.kind, d.range, d.message()))
        .collect();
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

    // Supertype chains of every type declared in the file. This is the
    // layer the backdating bug corrupted, and it is invisible from the
    // diagnostic output for many inputs.
    for item in tree.items.iter() {
        let vlie_def::Item::Class(class) = item else {
            continue;
        };
        let Some(name) = class.name.as_ref() else {
            continue;
        };
        let Some(tid) = vlie_def::resolve_type_id(db.db(), "", name.as_str()) else {
            continue;
        };
        let ty = vlie_types::Type::new(
            db.db(),
            vlie_types::TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        let chain: Vec<String> =
            vlie_infer::parameterized_supertypes(db.db(), vlie_def::ClassViewKey::POOL, ty)
                .iter()
                .map(|s| match s.kind(db.db()) {
                    vlie_types::TypeKind::Applied { base, .. } => {
                        base.fqn(db.db()).class_path.join(".")
                    }
                    other => format!("{other:?}"),
                })
                .collect();
        out.push(format!("supers {}: {}", name.as_str(), chain.join(",")));
    }
    out
}

fn compare_edit(
    name: &str,
    language: Language,
    before: &str,
    after: &str,
    dependencies: &[&str],
) -> (Vec<String>, Vec<String>) {
    let setup = |text| {
        let mut db = TestDb::new();
        for dep in dependencies {
            db.add_java(dep);
        }
        let sf = db.add_file_lang(text, language).0;
        db.seal_workspace();
        (db, sf)
    };
    let (mut db, sf) = setup(before);
    let warmed = observe(&db, sf);
    let edited: Arc<str> = Arc::from(after);
    sf.set_content(db.db_mut()).to(edited.clone());
    sf.set_content_hash(db.db_mut())
        .to(ContentHash::of(&edited));
    let incremental = observe(&db, sf);
    let (fresh_db, fresh_sf) = setup(after);
    let fresh = observe(&fresh_db, fresh_sf);
    assert_eq!(
        incremental, fresh,
        "[{name}] incremental mismatch on {after}"
    );
    (warmed, incremental)
}

fn assert_incremental_matches_fresh(name: &str, before: &str, after: &str) {
    compare_edit(name, Language::Java, before, after, &[]);
}

#[test]
fn body_edit() {
    assert_incremental_matches_fresh(
        "body edit",
        "class A { int f() { return 1; } }",
        "class A { int f() { int x = 2; return x; } }",
    );
}

#[test]
fn extends_clause_change() {
    assert_incremental_matches_fresh(
        "extends change",
        "class P { int v() { return 1; } } class Q {} class C extends P { int u() { return v(); } }",
        "class P { int v() { return 1; } } class Q {} class C extends Q { int u() { return v(); } }",
    );
}

#[test]
fn method_added() {
    assert_incremental_matches_fresh(
        "method added",
        "class A { int f() { return g(); } }",
        "class A { int f() { return g(); } int g() { return 1; } }",
    );
}

#[test]
fn method_removed() {
    assert_incremental_matches_fresh(
        "method removed",
        "class A { int f() { return g(); } int g() { return 1; } }",
        "class A { int f() { return g(); } }",
    );
}

#[test]
fn signature_changed() {
    assert_incremental_matches_fresh(
        "signature changed",
        "class A { int g(int x) { return x; } int f() { return g(1); } }",
        "class A { int g(String x) { return 0; } int f() { return g(1); } }",
    );
}

#[test]
fn field_type_changed() {
    assert_incremental_matches_fresh(
        "field type changed",
        "class A { int v = 1; int f() { return v; } }",
        "class A { String v = \"s\"; int f() { return v; } }",
    );
}

#[test]
fn same_name_binding_changes_site() {
    let (before, after) = compare_edit(
        "binding",
        Language::Java,
        "class A { int f() { int x = 1; return x; } }",
        "class A { int f() { int spare = 0; int x = 1; return x; } }",
        &[],
    );
    let site = |lines: Vec<String>| {
        lines
            .into_iter()
            .find(|line| line.starts_with("lookup Value x local x@"))
            .expect("target of x")
    };
    assert_ne!(site(before), site(after));
}

#[test]
fn explicit_import_changes_owner() {
    let (before, after) = compare_edit(
        "import",
        Language::Java,
        "import p.Box; class A { void f() { Box.use(); } }",
        "import q.Box; class A { void f() { Box.use(); } }",
        &[
            "package p; public class Box {}",
            "package q; public class Box {}",
        ],
    );
    assert!(
        before
            .iter()
            .any(|s| s.contains("lookup Type Box type p.Box"))
    );
    assert!(
        after
            .iter()
            .any(|s| s.contains("visible Type Box type q.Box"))
    );
}

#[test]
fn class_initializer_changes_parameter() {
    let (before, after) = compare_edit(
        "initializer",
        Language::Kotlin,
        "class C(seed: Int) { val n = seed }",
        "class C(other: Int) { val n = seed }",
        &[],
    );
    assert!(
        before
            .iter()
            .any(|s| s.contains("lookup Value seed local seed@") && s.contains("ClassInit"))
    );
    assert!(after.iter().any(|s| s == "lookup Value seed  / "));
}

#[test]
fn script_changes_declaration_order() {
    let (before, after) = compare_edit(
        "script",
        Language::KotlinScript,
        "val seed = 1\nfun helper() = seed\nfun read() = helper()",
        "fun helper() = seed\nval seed = 2\nfun read() = helper()",
        &[],
    );
    for (observations, index) in [(before, 0), (after, 1)] {
        assert!(
            observations
                .iter()
                .any(|s| s.starts_with("lookup Value seed script property")
                    && s.ends_with(&format!("#{index}")))
        );
        assert!(
            observations
                .iter()
                .any(|s| s.starts_with("visible Value helper item"))
        );
    }
}
