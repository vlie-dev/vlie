// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What one file's analysis answers, as text.

use std::collections::BTreeSet;

use rustc_hash::FxHashMap;
use vlie_core::{FileId, Language};
use vlie_hir_queries::{BindingId, Expr, FunctionLoc, ItemLoc};
use vlie_name_completion::CompletionCandidateKind;
use vlie_name_resolution::{Namespace, ResolvedName};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TestDb, TypeId};

use super::Observed;
use super::render::{function_address, render_def, render_origin, render_type};
use vlie_analysis::all_diagnostics;
use vlie_analysis::module_graph;

fn path(db: &dyn Db, file: FileId) -> String {
    db.lookup_file(file)
        .expect("fixture file")
        .path(db)
        .to_string()
}

fn binding_site<'db>(db: &'db dyn Db, owner: FunctionLoc<'db>, id: BindingId<'db>) -> String {
    let body = vlie_hir_queries::function_body(db, owner);
    let site = body
        .source_map
        .binding_name_range_at(id, vlie_hir_queries::body_base_offset(db, owner))
        .unwrap_or_else(|| {
            body.source_map
                .binding_range_at(id, vlie_hir_queries::body_base_offset(db, owner))
        });
    format!(
        "{}@{site:?} in {}",
        body.body.bindings[id].name,
        function_address(db, owner)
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
        Kind::TopLevel { file, item_index } => {
            return format!("item {}#{item_index}", path(db, file));
        }
    };
    describe(db, func, &target)
}

fn add_initializers<'db>(
    db: &'db dyn Db,
    file: FileId,
    class: &vlie_item_tree::ClassItem,
    loc: &ItemLoc,
    owners: &mut Vec<FunctionLoc<'db>>,
) {
    owners.push(FunctionLoc::class_init(db, file, loc.clone()));
    for (i, member) in class.members.iter().enumerate() {
        if let vlie_item_tree::MemberItem::Nested(nested) = member {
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
    let body = vlie_hir_queries::function_body(db, func);
    let map = vlie_name_resolution::file_import_map(db, sf);
    let render = |answers: &[ResolvedName<'db>]| {
        answers
            .iter()
            .map(|r| describe(db, func, r))
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut scoped_exprs: FxHashMap<_, Vec<_>> = FxHashMap::default();
    for (id, expr) in body.body.exprs.iter() {
        let scope = body
            .scopes
            .expr_scopes
            .get(&id)
            .copied()
            .unwrap_or(body.scopes.root);
        scoped_exprs.entry(scope).or_default().push(expr);
    }
    for (scope, _) in body.scopes.iter() {
        out.push(format!("scope {} {scope:?}", function_address(db, func)));
        let mut uses = BTreeSet::new();
        for expr in scoped_exprs.remove(&scope).into_iter().flatten() {
            match expr {
                Expr::Path(p) => uses.extend(p.segments.first().cloned()),
                Expr::Call {
                    receiver: None,
                    method_name,
                    ..
                } => {
                    uses.insert(method_name.clone());
                    let calls = vlie_name_resolution::resolve_callee_in_body(
                        db,
                        &map,
                        func,
                        &body,
                        scope,
                        method_name,
                        &vlie_inference_bodies::InferredFacts,
                    );
                    out.push(format!("call {method_name} {}", render(&calls)));
                }
                _ => {}
            }
        }
        for ns in [Namespace::Value, Namespace::Type, Namespace::Both] {
            let mut names = uses.clone();
            for candidate in vlie_name_completion::visible_names_at(
                db,
                func,
                scope,
                ns,
                None,
                &vlie_inference_bodies::InferredFacts,
            ) {
                let site = candidate_site(db, func, &candidate.kind);
                out.push(format!("visible {ns:?} {} {site}", candidate.name));
                names.insert(candidate.name);
            }
            for name in names {
                let targets = vlie_name_resolution::resolve_name_in_body(
                    db,
                    &map,
                    func,
                    &body,
                    scope,
                    &name,
                    ns,
                    &vlie_inference_bodies::InferredFacts,
                );
                let any = vlie_name_resolution::resolve_name_in_body_any(
                    db,
                    &map,
                    func,
                    &body,
                    scope,
                    &name,
                    ns,
                    &vlie_inference_bodies::InferredFacts,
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
    let tree = vlie_item_tree::queries::item_tree(db.db(), sf);
    let mut owners = vlie_hir_queries::file_functions(db.db(), sf);
    if sf.language(db.db()) != Language::Java {
        for (i, item) in tree.items.iter().enumerate() {
            if let vlie_item_tree::Item::Class(class) = item {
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
    let types = vlie_declaration_index::workspace_type_index(db.db());
    let file_id = sf.file_id(db.db());
    let view = vlie_declaration_index::ClassViewKey::of_file(db.db(), file_id);
    for item in tree.items.iter() {
        let vlie_item_tree::Item::Class(class) = item else {
            continue;
        };
        let Some(name) = class.name.as_ref() else {
            continue;
        };
        if let Some(&tid) = types
            .lookup(&package, name.as_str())
            .iter()
            .find(|tid| tid.origin_ref(db.db()) == &DeclOrigin::Source(file_id))
        {
            observe_supertypes(db, view, class, tid, &mut out);
        }
    }
    observe_inference(db, sf, &mut out);
    Observed {
        text: sf.content(db.db()).to_string(),
        diagnostics,
        queries: out,
    }
}

/// The inference of every function of `sf`, as text: each local's and
/// expression's type and each resolved call's target, which is where a
/// method type parameter's identity reaches a Salsa-stored result, and
/// the return type a Kotlin expression body infers for itself.
fn observe_inference(db: &TestDb, sf: vlie_salsa::SourceFile, out: &mut Vec<String>) {
    for func in vlie_hir_queries::file_functions(db.db(), sf).iter() {
        let inference = vlie_inference_bodies::inference(db.db(), *func);
        let slot = out.len();
        for (binding, ty) in inference.binding_types.iter() {
            out.push(format!(
                "binding {slot}.{}: {}",
                binding.into_raw().into_u32(),
                render_type(db, *ty)
            ));
        }
        for (expr, ty) in inference.expr_types.iter() {
            out.push(format!(
                "expr {slot}.{}: {}",
                expr.into_raw().into_u32(),
                render_type(db, ty)
            ));
        }
        for (expr, def) in inference.call_resolutions.iter() {
            out.push(format!(
                "call {slot}.{}: {}",
                expr.into_raw().into_u32(),
                render_def(db, def)
            ));
        }
        for (expr, def) in inference.operator_resolutions() {
            out.push(format!(
                "operator {slot}.{}: {}",
                expr.into_raw().into_u32(),
                render_def(db, def)
            ));
        }
        if sf.language(db.db()) == vlie_salsa::Language::Kotlin {
            let ret = vlie_inference_bodies::fn_inferred_return_type(db.db(), *func);
            out.push(format!(
                "inferred return {slot}: {}",
                ret.map_or_else(|| "none".to_string(), |t| render_type(db, t))
            ));
        }
    }
}

/// The supertype chain of `class`, declared as `tid`, and of its member types.
/// This is the layer a backdating defect corrupts while many inputs report the
/// same diagnostics.
fn observe_supertypes<'db>(
    db: &'db TestDb,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: &vlie_item_tree::ClassItem,
    tid: TypeId<'db>,
    out: &mut Vec<String>,
) {
    let ty = vlie_type_model::Type::new(
        db.db(),
        vlie_type_model::TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        vlie_type_model::Nullability::NotNull,
    );
    let chain: Vec<String> = vlie_inference_bodies::parameterized_supertypes(db.db(), view, ty)
        .iter()
        .map(|&supertype| render_type(db, supertype))
        .collect();
    out.push(format!(
        "supers {}: {}",
        type_name(db.db(), tid),
        chain.join(",")
    ));
    for member in class.members.iter() {
        let vlie_item_tree::MemberItem::Nested(nested) = member else {
            continue;
        };
        let Some(name) = nested.name.as_ref() else {
            continue;
        };
        if let Some(tid) =
            vlie_declaration_index::declared_nested_type_id_in(db.db(), view, tid, name.as_str())
        {
            observe_supertypes(db, view, nested, tid, out);
        }
    }
}

/// The module graph, each module with its directives and packages, and each
/// of its descriptors by path.
pub(super) fn observe_modules(db: &TestDb) -> Vec<String> {
    let db: &dyn Db = db.db();
    let graph = module_graph::module_graph(db);
    let mut out = Vec::new();
    for module in graph.modules.iter() {
        out.push(format!(
            "module {} of {}, {:?}",
            module.name,
            path(db, module.file),
            module.deprecation
        ));
        out.extend(module.requires.iter().map(|d| format!("{d:?}")));
        out.extend(module.exports.iter().map(|d| format!("{d:?}")));
        out.extend(module.provides.iter().map(|d| format!("{d:?}")));
        out.push(format!("packages {:?}", module.packages));
        for descriptor in &module.descriptors {
            out.push(format!(
                "descriptor {} at {}, {:?}, test={}: {:?}, {:?}",
                path(db, descriptor.file),
                descriptor.root_dir,
                descriptor.compilation,
                descriptor.test,
                descriptor.requires,
                descriptor.exports
            ));
        }
    }
    let files = db.workspace().expect("a sealed workspace").files(db);
    for &file in files.iter() {
        let source = db.lookup_file(file).expect("a workspace file");
        let owner = module_graph::file_module(db, source);
        out.push(format!("{} is in {owner:?}", path(db, file)));
    }
    assert_eq!(graph.has_named_module, !graph.modules.is_empty());
    out
}

/// The findings of the compilations, each by its module, code and level.
pub(super) fn observe_compilation(db: &TestDb) -> Vec<String> {
    vlie_analysis::compilation_diagnostics(db.db())
        .iter()
        .map(|found| format!("{found:?}"))
        .collect()
}

// PROBE-BEGIN
#[test]
fn zz_probe_phases() {
    use super::Texts;
    fn cpu() -> f64 {
        let s = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
        s.split(' ').next().unwrap().parse::<f64>().unwrap() / 1e6
    }
    let mut log = String::new();
    let class = "interface I\nopen class V { operator fun plus(o: V): V = o; operator fun compareTo(o: V): Int = 0; operator fun get(i: Int): V = this; operator fun set(i: Int, v: V) {} }\nclass Sub : V(), I";
    let object = "open class P { fun v(): Int = 1 }\nopen class Q\nfun run(p: P): Int {\n val obj = object {\n val pad: Int = 0\n fun <T : P> use(t: T): Int = t.v()\n fun <T : P> id(t: T): T = t\n }\n return obj.id(p).v()\n}\n";
    for text in [class, object] {
        let texts = Texts(vec![("src/V.kt", Some(text))]);
        let db = texts.fresh();
        let sf = db.db().lookup_file(super::file_id(0)).unwrap();
        let mut warm = Vec::new();
        let t = cpu();
        observe(&db, sf);
        log += &format!("\nfirst {:.1}", cpu() - t);
        let db = db.db();
        for f in vlie_hir_queries::file_functions(db, sf) {
            observe_names(db, sf, f, &mut warm);
        }
        let map = vlie_name_resolution::file_import_map(db, sf);
        for func in vlie_hir_queries::file_functions(db, sf) {
            let body = vlie_hir_queries::function_body(db, func);
            log += &format!("\n{}", function_address(db, func));
            for (scope, _) in body.scopes.iter() {
                for ns in [Namespace::Value, Namespace::Type, Namespace::Both] {
                    let t = cpu();
                    let names = vlie_name_completion::visible_names_at(
                        db,
                        func,
                        scope,
                        ns,
                        None,
                        &vlie_inference_bodies::InferredFacts,
                    );
                    let visible = cpu() - t;
                    let t = cpu();
                    for c in &names {
                        candidate_site(db, func, &c.kind);
                    }
                    let site = cpu() - t;
                    let mut each = Vec::new();
                    let (mut one, mut any, mut text) = (0.0, 0.0, 0.0);
                    for c in &names {
                        let t = cpu();
                        let a = vlie_name_resolution::resolve_name_in_body(
                            db,
                            &map,
                            func,
                            &body,
                            scope,
                            &c.name,
                            ns,
                            &vlie_inference_bodies::InferredFacts,
                        );
                        let t1 = cpu();
                        vlie_name_resolution::resolve_name_in_body_any(
                            db,
                            &map,
                            func,
                            &body,
                            scope,
                            &c.name,
                            ns,
                            &vlie_inference_bodies::InferredFacts,
                        );
                        let t2 = cpu();
                        for r in &a {
                            describe(db, func, r);
                        }
                        let t3 = cpu();
                        one += t1 - t;
                        any += t2 - t1;
                        text += t3 - t2;
                        each.push((((t2 - t) * 1000.0) as u64, c.name.to_string()));
                    }
                    each.sort();
                    each.reverse();
                    each.truncate(4);
                    log += &format!(
                        "\n  {scope:?} {ns:?} n={} visible {visible:.2} site {site:.2} one {one:.2} any {any:.2} text {text:.2} {each:?}",
                        names.len()
                    );
                }
            }
        }
    }
    panic!("{log}");
}
// PROBE-END
