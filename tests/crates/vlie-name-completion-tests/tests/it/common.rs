// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Helpers that find a scope in a body and spell the names visible in it.

use std::collections::BTreeMap;
use std::sync::Arc;

use smallvec::SmallVec;
use vlie_declaration_types::{ItemLoc, MemberDeclKind};
use vlie_hir_queries::{BodyWithSourceMap, Expr, FunctionLoc, ScopeKind, function_body};
use vlie_item_tree::MemberItem;
use vlie_name_completion::{CompletionCandidate, CompletionCandidateKind};
use vlie_name_resolution::{FileImportMap, Namespace, ResolvedName, ScopeIdx, WrittenFacts};
use vlie_salsa::{Db, FileId, SourceFile, TestDb, TypeId};

/// The body of member `member` of the file's first top-level class, or of its
/// first top-level function.
pub fn func_loc(db: &TestDb, sf: SourceFile, member: u32) -> FunctionLoc<'_> {
    FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), member)
}

/// The innermost scope of the last block in the body, where its last local is
/// in scope, or the root scope of a body with no block.
pub fn innermost_block_scope<'db>(bws: &BodyWithSourceMap<'db>) -> ScopeIdx<'db> {
    bws.scopes
        .iter()
        .rfind(|(_, s)| matches!(s.kind, ScopeKind::Block | ScopeKind::Declaration))
        .map_or(bws.scopes.root, |(idx, _)| idx)
}

/// `visible_names_at` with the facts syntax alone gives.
pub fn visible_names_at<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    scope: ScopeIdx<'db>,
    ns: Namespace,
    prefix: Option<&str>,
) -> Vec<CompletionCandidate<'db>> {
    vlie_name_completion::visible_names_at(db, func, scope, ns, prefix, &WrittenFacts)
}

/// `resolve_name_in_body` with the facts syntax alone gives.
pub fn resolve_name_in_body<'db>(
    db: &'db dyn Db,
    imports: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    ns: Namespace,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    vlie_name_resolution::resolve_name_in_body(
        db,
        imports,
        func,
        body,
        scope,
        name,
        ns,
        &WrittenFacts,
    )
}

/// The body and the scope in it that hold the call `here()` of `sf`.
pub fn here(db: &TestDb, sf: SourceFile) -> (FunctionLoc<'_>, ScopeIdx<'_>) {
    call_site(db, sf, "here")
}

/// The body and the scope in it that hold the call `marker()` of `sf`.
pub fn call_site<'db>(
    db: &'db TestDb,
    sf: SourceFile,
    marker: &str,
) -> (FunctionLoc<'db>, ScopeIdx<'db>) {
    call_site_in(db.db(), sf, marker)
}

/// [`call_site`] in any database, as a clone on another thread.
pub fn call_site_in<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    marker: &str,
) -> (FunctionLoc<'db>, ScopeIdx<'db>) {
    for func in vlie_hir_queries::file_functions(db, sf) {
        let body = function_body(db, func);
        for (id, expr) in body.body.exprs.iter() {
            if matches!(expr, Expr::Call { receiver: None, method_name, .. } if method_name == marker)
            {
                return (func, body.scopes.scope_of(id));
            }
        }
    }
    panic!("no call `{marker}()` in the file");
}

/// A database over the Java or Kotlin text `source`.
pub fn single(language: vlie_salsa::Language, source: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let (sf, _) = db.add_file_lang(source, language);
    db.seal_workspace();
    (db, sf)
}

/// A database over `texts`, and the file of the last one.
pub fn files(texts: &[(vlie_salsa::Language, &str)]) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let mut last = None;
    for &(language, text) in texts {
        last = Some(db.add_file_lang(text, language).0);
    }
    db.seal_workspace();
    (db, last.expect("a text"))
}

/// Compile `files` as one compilation with the Kotlin API version `api`, under
/// a compiler of a newer language version.
pub fn set_kotlin_api(db: &mut TestDb, files: &[SourceFile], api: &str) {
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};
    let versions = vlie_salsa::LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        vlie_core::TargetVersions {
            kotlin: vlie_core::KotlinVersion::V2_2,
            ..vlie_core::TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(versions);
    let id = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let by_file: BTreeMap<_, _> = files
        .iter()
        .map(|sf| (sf.file_id(db.db()), id.clone()))
        .collect();
    let compilation = Compilation {
        kotlinc: Some(Arc::new(KotlincOptions::parse(&[format!(
            "-api-version={api}"
        )]))),
        ..Compilation::default()
    };
    let compilations = FileCompilations::new(
        db.db(),
        by_file,
        std::iter::once((id, compilation)).collect(),
    );
    db.db_mut().set_file_compilations(compilations);
}

/// The candidates of `ns` at the call `here()` of `sf`, as [`spell`] writes
/// them, in their order.
pub fn visible_here(db: &TestDb, sf: SourceFile, ns: Namespace) -> Vec<String> {
    let (func, scope) = here(db, sf);
    visible_names_at(db.db(), func, scope, ns, None)
        .iter()
        .map(|candidate| spell(db.db(), func, candidate))
        .collect()
}

/// The candidates named one of `names` at `here()`, in the list's order.
pub fn named_here(db: &TestDb, sf: SourceFile, ns: Namespace, names: &[&str]) -> Vec<String> {
    let (func, scope) = here(db, sf);
    visible_names_at(db.db(), func, scope, ns, None)
        .iter()
        .filter(|candidate| names.contains(&candidate.name.as_str()))
        .map(|candidate| spell(db.db(), func, candidate))
        .collect()
}

/// A candidate as text: what declares it, then its name. `local x#1` is the
/// second `x` the body declares, `captured(f) x#0` the first `x` of the
/// enclosing body `f`, `A.B.x` a member of `A.B`, `x()` a method or function,
/// `ext A.x` a member an extension receiver of class `A` gives, `type p.A` a
/// class, `own x:1` the file's own item 1 and `other x:1` another file's.
pub fn spell<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    candidate: &CompletionCandidate<'db>,
) -> String {
    let name = candidate.name.as_str();
    match candidate.kind {
        CompletionCandidateKind::Local(binding) => {
            format!("local {}", nth_binding(db, func, binding))
        }
        CompletionCandidateKind::Captured { owner, binding } => {
            let tree = vlie_item_tree::queries::item_tree(
                db,
                db.lookup_file(owner.file(db)).expect("the owner's file"),
            );
            let declaring = owner
                .declaration(db, tree)
                .map_or_else(|| "init".into(), |f| f.name.as_str().to_owned());
            format!("captured({declaring}) {}", nth_binding(db, owner, binding))
        }
        CompletionCandidateKind::TopLevel { file, item_index } => {
            let whose = if file == func.file(db) {
                "own"
            } else {
                "other"
            };
            format!("{whose} {name}:{item_index}")
        }
        CompletionCandidateKind::Member {
            owner,
            member_index,
        } => member(db, func.file(db), owner, member_index),
        CompletionCandidateKind::Type(class) => format!("type {}", class.fqn(db).display()),
        CompletionCandidateKind::Extension {
            receiver,
            member_index,
        } => format!("ext {}", member(db, func.file(db), receiver, member_index)),
    }
}

fn nth_binding<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> String {
    let body = function_body(db, func);
    let name = &body.body.bindings[binding].name;
    let nth = body
        .body
        .bindings
        .iter()
        .filter(|(_, other)| other.name == *name)
        .position(|(id, _)| id == binding)
        .expect("the binding is in its body");
    format!("{name}#{nth}")
}

fn member<'db>(db: &'db dyn Db, from: FileId, owner: TypeId<'db>, index: u32) -> String {
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
        let name = match &members[index as usize] {
            MemberItem::Method(m) => format!("{}()", m.name.as_str()),
            MemberItem::Field(f) => f.name.as_str().to_owned(),
            MemberItem::Property(p) => p.name.as_str().to_owned(),
            MemberItem::EnumConstant(c) => c.name.as_str().to_owned(),
            _ => panic!("a member with no value: {index}"),
        };
        return format!("{}.{name}", class_name(db, owner));
    }
    let decl = vlie_declaration_index::type_decl_from(db, from, owner);
    let member = decl.member(db, index).expect("the owner has the member");
    let call = if matches!(member.kind, MemberDeclKind::Method { .. }) {
        "()"
    } else {
        ""
    };
    format!("{}.{}{call}", class_name(db, owner), member.name.as_str())
}

fn class_name<'db>(db: &'db dyn Db, class: TypeId<'db>) -> String {
    if matches!(class.origin(db), vlie_salsa::DeclOrigin::Anonymous { .. }) {
        return "<anonymous>".to_owned();
    }
    class.fqn(db).class_path.join(".")
}
